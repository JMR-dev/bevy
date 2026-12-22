//! Descriptor heaps: host-visible buffers that sets are written into.

use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::math::{heap_needs, next_slot, DescriptorBufferLimits, HeapKind};
use super::set::DescriptorBufferSet;
use crate::buffer::{Buffer, BufferDesc};
use crate::descriptor::features::descriptor_buffer_properties;
use crate::descriptor::{DescriptorError, SetLayout};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryAllocator, MemoryUsage};

/// A buffer of descriptors. Sets take slots from it in order; the slots
/// come back all at once with [`DescriptorHeap::reset`].
#[derive(Debug)]
pub struct DescriptorHeap {
    buffer: Arc<Buffer>,
    kind: HeapKind,
    address: vk::DeviceAddress,
    limits: DescriptorBufferLimits,
    /// Where the last slot ends. The lock also covers mapping the buffer,
    /// which only one caller can do at a time.
    cursor: Mutex<u64>,
}

impl DescriptorHeap {
    /// A heap of `size` bytes holding descriptors of `kind`.
    ///
    /// Its buffer stays private, since host writes to it would replace
    /// descriptors the GPU may be reading:
    ///
    /// ```compile_fail,E0624
    /// # fn write_around(heap: &bevy_vulkan_rhi::descriptor::buffer::DescriptorHeap) {
    /// heap.buffer().map();
    /// # }
    /// ```
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        name: &str,
        kind: HeapKind,
        size: u64,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let properties = descriptor_buffer_properties(device)
            .ok_or(DescriptorError::FeatureNotEnabled("descriptorBuffer"))?;
        let limits = DescriptorBufferLimits::new(&properties, robust_buffer_access(device));
        let desc = BufferDesc {
            name,
            size,
            usage: kind.usage() | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            memory: MemoryUsage::Upload,
            lifetime: Lifetime::General,
            priority: None,
        };
        let buffer = Buffer::new(allocator, &desc)?;
        let address = buffer.device_address()?;
        if !address.is_multiple_of(limits.offset_alignment.max(1)) {
            return Err(DescriptorError::Invalid(
                "the heap's address isn't aligned to descriptorBufferOffsetAlignment",
            )
            .into());
        }
        Ok(Arc::new(Self {
            buffer,
            kind,
            address,
            limits,
            cursor: Mutex::new(0),
        }))
    }

    /// The buffer the descriptors live in.
    pub(crate) fn buffer(&self) -> &Arc<Buffer> {
        &self.buffer
    }

    /// What the heap holds.
    pub fn kind(&self) -> HeapKind {
        self.kind
    }

    /// The buffer's device address.
    pub fn address(&self) -> vk::DeviceAddress {
        self.address
    }

    /// The device's descriptor buffer limits.
    pub fn limits(&self) -> &DescriptorBufferLimits {
        &self.limits
    }

    /// A zeroed slot for a set of `layout`, which must be buffer-backed and
    /// hold only descriptors this heap can.
    pub fn allocate(
        self: &Arc<Self>,
        layout: &Arc<SetLayout>,
    ) -> Result<Arc<DescriptorBufferSet>, VulkanError> {
        layout.require_on(self.buffer.device())?;
        let buffer_layout = layout.buffer_layout().ok_or(DescriptorError::Invalid(
            "only buffer-backed layouts have sets in descriptor heaps",
        ))?;
        let (resources, samplers) = heap_needs(layout.desc());
        if !self.kind.serves(resources, samplers) {
            return Err(DescriptorError::Invalid(
                "the heap can't hold every descriptor type of the layout",
            )
            .into());
        }
        let zeros = alloc::vec![0_u8; usize::try_from(buffer_layout.size).unwrap_or(0)];
        let mut cursor = self.lock();
        let alignment = self.limits.offset_alignment;
        let slot = next_slot(*cursor, buffer_layout.size, alignment, self.buffer.size())
            .ok_or(DescriptorError::Invalid("the descriptor heap is full"))?;
        self.limits
            .check_range(self.kind, slot.start, buffer_layout.size)?;
        self.buffer.map()?.write(slot.start, &zeros)?;
        *cursor = slot.end;
        Ok(DescriptorBufferSet::new(self, layout, slot.start))
    }

    /// Locks the heap, as mapping its buffer requires.
    pub(super) fn lock(&self) -> MutexGuard<'_, u64> {
        self.cursor.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes every slot back. Fails while anything else holds the heap: a
    /// set from it, or a command list that bound it and hasn't finished.
    pub fn reset(self: &mut Arc<Self>) -> Result<(), DescriptorError> {
        let heap = Arc::get_mut(self).ok_or(DescriptorError::Invalid(
            "the heap is still held by a set or an unfinished command list",
        ))?;
        *heap
            .cursor
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = 0;
        Ok(())
    }
}

fn robust_buffer_access(device: &DeviceShared) -> bool {
    device.enabled_features().core().robust_buffer_access == vk::TRUE
}
