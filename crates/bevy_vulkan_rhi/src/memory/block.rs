//! A piece of device memory, freed when dropped.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::ptr::NonNull;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;
use gpu_allocator::vulkan::Allocation;

use super::mapping::HostMapping;
use super::raw::{self, RawMemory};
use super::{AllocationRequest, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
use crate::capabilities::capability::Feature;
use crate::commands::CommandError;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// What the holder of a mapping may touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostAccess {
    /// All of it, so no submission may use the memory meanwhile.
    Whole,
    /// Only parts no submission uses, which the holder keeps track of.
    UnusedParts,
}

/// Device memory bound to one resource. Dropping it frees the memory, so the
/// resource must be destroyed first.
#[derive(Debug)]
pub struct MemoryBlock {
    kind: Kind,
    /// The size asked for; gpu-allocator's may be rounded up from it.
    size: u64,
    /// What the block was requested for. Mapping follows this rather than the
    /// memory type, which on some devices is host visible for every usage.
    usage: MemoryUsage,
    /// The access of the [`HostMapping`] alive, if any, so at most one
    /// exists at a time.
    mapped: Mutex<Option<HostAccess>>,
    allocator: Arc<MemoryAllocator>,
}

#[derive(Debug)]
enum Kind {
    /// `None` only during `drop`, which hands the allocation back.
    Managed(Option<Allocation>, Lifetime),
    Raw(RawMemory),
}

impl MemoryBlock {
    pub(super) fn managed(
        allocator: Arc<MemoryAllocator>,
        allocation: Allocation,
        request: &AllocationRequest<'_>,
    ) -> Self {
        let kind = Kind::Managed(Some(allocation), request.lifetime);
        Self::new(allocator, kind, request.requirements.size, request.usage)
    }

    pub(super) fn raw(
        allocator: Arc<MemoryAllocator>,
        raw: RawMemory,
        request: &AllocationRequest<'_>,
    ) -> Self {
        let size = raw.size;
        Self::new(allocator, Kind::Raw(raw), size, request.usage)
    }

    fn new(allocator: Arc<MemoryAllocator>, kind: Kind, size: u64, usage: MemoryUsage) -> Self {
        Self {
            kind,
            size,
            usage,
            mapped: Mutex::new(None),
            allocator,
        }
    }

    fn allocation(&self) -> &Allocation {
        match &self.kind {
            Kind::Managed(Some(allocation), _) => allocation,
            Kind::Managed(None, _) | Kind::Raw(_) => {
                unreachable!("only managed blocks are asked, and only before drop")
            }
        }
    }

    /// The `VkDeviceMemory` the block lives in.
    pub fn memory(&self) -> vk::DeviceMemory {
        match &self.kind {
            Kind::Managed(..) => {
                // SAFETY: the handle is only read, and the block keeps it alive.
                unsafe { self.allocation().memory() }
            }
            Kind::Raw(raw) => raw.memory,
        }
    }

    /// Offset of the block within [`Self::memory`].
    pub fn offset(&self) -> u64 {
        match &self.kind {
            Kind::Managed(..) => self.allocation().offset(),
            Kind::Raw(_) => 0,
        }
    }

    /// Size of the block in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Property flags of the block's memory type.
    pub fn properties(&self) -> vk::MemoryPropertyFlags {
        match &self.kind {
            Kind::Managed(..) => self.allocation().memory_properties(),
            Kind::Raw(raw) => raw.properties,
        }
    }

    /// Whether the block has a `VkDeviceMemory` of its own.
    pub fn is_dedicated(&self) -> bool {
        match &self.kind {
            Kind::Managed(..) => self.allocation().is_dedicated(),
            Kind::Raw(_) => true,
        }
    }

    /// Whether the block came from the raw `vkAllocateMemory` path.
    pub fn is_raw(&self) -> bool {
        matches!(self.kind, Kind::Raw(_))
    }

    /// Changes how strongly the driver keeps the memory on the device when
    /// it runs short, from 0 to 1. Needs the `pageableDeviceLocalMemory`
    /// feature and a block with memory of its own, since a priority covers
    /// a whole `VkDeviceMemory`.
    ///
    /// NVIDIA's Linux driver 620.85.02 sometimes deadlocked closing a device
    /// in tests of this call, probably because of that feature.
    pub fn set_priority(&self, priority: f32) -> Result<(), VulkanError> {
        let feature = Feature::PAGEABLE_DEVICE_LOCAL_MEMORY;
        let device = self.device();
        let fns = device
            .extension_fns
            .pageable_device_local_memory
            .as_ref()
            .filter(|_| device.has(feature))
            .ok_or(CommandError::FeatureNotEnabled(feature.name()))?;
        check_priority(priority, self.is_dedicated())?;
        // SAFETY: the block keeps its memory alive, the feature is on and
        // the priority is in range.
        unsafe {
            (fns.fp().set_device_memory_priority_ext)(
                device.raw().handle(),
                self.memory(),
                priority,
            );
        }
        Ok(())
    }

    /// The handle types the memory can be exported as, its allocation size
    /// and its memory type index; `None` unless it was made exportable.
    #[cfg_attr(not(unix), expect(dead_code, reason = "only Unix exports descriptors"))]
    pub(crate) fn export_info(&self) -> Option<(vk::ExternalMemoryHandleTypeFlags, u64, u32)> {
        match &self.kind {
            Kind::Raw(raw) if !raw.exportable.is_empty() => {
                Some((raw.exportable, raw.size, raw.type_index))
            }
            Kind::Raw(_) | Kind::Managed(..) => None,
        }
    }

    /// Maps the block for host `access`; only one mapping may exist at a
    /// time.
    pub(crate) fn map(&self, access: HostAccess) -> Result<HostMapping<'_>, VulkanError> {
        let pointer = self
            .mapped_pointer()
            .filter(|_| self.usage.is_host_visible())
            .ok_or(MemoryError::NotHostVisible)?;
        let mut mapped = self.lock_mapped();
        if mapped.is_some() {
            return Err(MemoryError::AlreadyMapped.into());
        }
        *mapped = Some(access);
        Ok(HostMapping::new(self, pointer.cast()))
    }

    pub(super) fn release_mapping(&self) {
        *self.lock_mapped() = None;
    }

    /// Whether a mapping is alive that submissions must not overlap.
    pub(crate) fn is_mapped_whole(&self) -> bool {
        *self.lock_mapped() == Some(HostAccess::Whole)
    }

    fn lock_mapped(&self) -> MutexGuard<'_, Option<HostAccess>> {
        // The value is replaced whole, so a poisoned lock still holds a
        // usable one.
        self.mapped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn allocator(&self) -> &MemoryAllocator {
        &self.allocator
    }

    /// The device the memory belongs to.
    pub fn device(&self) -> &Arc<DeviceShared> {
        &self.allocator.device
    }

    /// Size of the whole `VkDeviceMemory`, when known, for flush ranges.
    pub(super) fn memory_size(&self) -> Option<u64> {
        match &self.kind {
            Kind::Managed(..) => None,
            Kind::Raw(raw) => Some(raw.size),
        }
    }

    fn mapped_pointer(&self) -> Option<NonNull<c_void>> {
        match &self.kind {
            Kind::Managed(..) => self.allocation().mapped_ptr(),
            Kind::Raw(raw) => raw.mapped,
        }
    }
}

/// Checks `priority` may be set on a block, which `is_dedicated` says has
/// memory of its own.
fn check_priority(priority: f32, is_dedicated: bool) -> Result<(), MemoryError> {
    check_priority_range(priority)?;
    if !is_dedicated {
        return Err(MemoryError::SharedMemory);
    }
    Ok(())
}

pub(super) fn check_priority_range(priority: f32) -> Result<(), MemoryError> {
    if (0.0..=1.0).contains(&priority) {
        Ok(())
    } else {
        Err(MemoryError::InvalidPriority(priority))
    }
}

impl Drop for MemoryBlock {
    fn drop(&mut self) {
        match &mut self.kind {
            Kind::Managed(allocation, lifetime) => {
                let Some(allocation) = allocation.take() else {
                    return;
                };
                if let Err(error) = self.allocator.allocator(*lifetime).free(allocation) {
                    tracing::error!("gpu-allocator failed to free memory: {error}");
                }
            }
            // SAFETY: the owning resource was destroyed before its memory, and
            // no mapping outlives the block.
            Kind::Raw(raw) => unsafe { raw::free(&self.allocator.device, raw) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{check_priority, MemoryError};

    #[test]
    fn priorities_are_from_0_to_1_and_cover_whole_memory() {
        for priority in [0.0, 0.5, 1.0] {
            assert!(check_priority(priority, true).is_ok(), "{priority}");
        }
        for priority in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            assert!(
                matches!(
                    check_priority(priority, true),
                    Err(MemoryError::InvalidPriority(_))
                ),
                "{priority}"
            );
        }
        assert!(matches!(
            check_priority(0.5, false),
            Err(MemoryError::SharedMemory)
        ));
    }
}
