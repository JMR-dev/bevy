//! An acceleration structure in a buffer of its own. It keeps the bottom
//! levels and micromaps the GPU may still read through it, and remembers how
//! it was last built, for updates and compaction.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;
use tracing::debug;

use super::generation::LiveGenerations;
use super::{AccelError, AccelLimits, BuiltState, Form, Generation, Level, Live, SerializedHeader};
use crate::buffer::{Buffer, BufferDesc};
use crate::capabilities::capability::Feature;
use crate::commands::Completion;
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{Lifetime, MemoryAllocator, MemoryUsage};

/// A top- or bottom-level acceleration structure.
///
/// It keeps the bottom levels and micromaps alive that its contents read,
/// those of the build, copy or deserialization last recorded into it
/// included. Once it is written again in place, it lets go of what only the
/// old contents read as soon as that submission has finished and
/// [`QueueTimeline::maintain`](crate::commands::QueueTimeline::maintain)
/// sees it. Contents that another queue hadn't finished writing when it was
/// submitted stay until a later one replaces them.
///
/// A list that is dropped, or refused when submitted, still counts as the
/// last recorded: write the structure again before copying or updating it.
#[derive(Debug)]
pub struct AccelerationStructure {
    raw: vk::AccelerationStructureKHR,
    level: Level,
    size: u64,
    address: vk::DeviceAddress,
    state: Mutex<State>,
    /// Last, so the structure is destroyed before its storage.
    buffer: Arc<Buffer>,
}

/// What a recorded build or copy leaves in a structure.
#[derive(Clone, Debug)]
pub(crate) struct BuildRecord {
    pub state: BuiltState,
    /// Each geometry's form, which updates keep.
    pub forms: Vec<Form>,
    /// Bytes that hold it in compacted form, if a compacting copy made it
    /// or the source it was updated or cloned from.
    pub compacted_size: Option<u64>,
    /// The bottom levels and micromaps its contents read.
    pub generation: Arc<Generation>,
}

#[derive(Debug, Default)]
struct State {
    built: Option<BuildRecord>,
    /// What submissions wrote here, and the GPU may still read.
    live: LiveGenerations,
}

impl AccelerationStructure {
    /// A `level` structure of `size` bytes, from
    /// [`build_sizes`](super::build_sizes) or a compacted size query.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        name: &str,
        level: Level,
        size: u64,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let fns = functions(device)?;
        let buffer = Buffer::new(
            allocator,
            &BufferDesc {
                name,
                size,
                usage: vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                memory: MemoryUsage::DeviceLocal,
                lifetime: Lifetime::General,
                priority: None,
            },
        )?;
        let info = vk::AccelerationStructureCreateInfoKHR::default()
            .buffer(buffer.raw())
            .size(size)
            .ty(match level {
                Level::Top => vk::AccelerationStructureTypeKHR::TOP_LEVEL,
                Level::Bottom => vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
            });
        // SAFETY: the buffer is new, has storage usage and holds `size`
        // bytes from offset 0.
        let raw = unsafe { fns.create_acceleration_structure(&info, None) }
            .during("vkCreateAccelerationStructureKHR")?;
        let address_info =
            vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(raw);
        // SAFETY: the structure was just made on this device.
        let address = unsafe { fns.get_acceleration_structure_device_address(&address_info) };
        let structure = Arc::new(Self {
            raw,
            level,
            size,
            address,
            state: Mutex::new(State::default()),
            buffer,
        });
        // SAFETY: as above.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(structure)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::AccelerationStructureKHR {
        self.raw
    }

    /// Top or bottom.
    pub fn level(&self) -> Level {
        self.level
    }

    /// The bytes it holds.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The address instances name it by.
    pub fn address(&self) -> vk::DeviceAddress {
        self.address
    }

    /// Whether `device` can deserialize the structure `header` came from.
    pub fn is_compatible(
        device: &DeviceShared,
        header: &SerializedHeader,
    ) -> Result<bool, VulkanError> {
        let fns = functions(device)?;
        let info = vk::AccelerationStructureVersionInfoKHR::default().version_data(&header.version);
        // SAFETY: the version is the 32 bytes the info points to, alive
        // for the call.
        let compatibility = unsafe { fns.get_device_acceleration_structure_compatibility(&info) };
        Ok(compatibility == vk::AccelerationStructureCompatibilityKHR::COMPATIBLE)
    }

    /// The device it belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        self.buffer.device()
    }

    /// How the last recorded build made it, if one was recorded.
    pub(crate) fn built(&self) -> Option<BuiltState> {
        self.record().map(|record| record.state)
    }

    /// All that the last recorded build or copy left, if there was one.
    pub(crate) fn record(&self) -> Option<BuildRecord> {
        self.lock().built.clone()
    }

    /// Notes what a recorded build, copy or deserialization leaves here.
    pub(crate) fn note_build(&self, built: BuildRecord) {
        let previous = self.lock().built.replace(built);
        // Unlocked by now: this may free what an unsubmitted list named.
        drop(previous);
    }

    /// The contents that a submission about to be made on the timeline of
    /// `completion`, which writes the structure, replaces.
    pub(crate) fn replaced_on(&self, completion: &Arc<Completion>) -> Vec<Live> {
        self.lock().live.replaced_on(completion, |other| {
            other
                .reached()
                .inspect_err(|error| debug!("contents another queue wrote stay: {error}"))
                .ok()
        })
    }

    /// Notes that the submission which replaces `replaced`, as
    /// [`Self::replaced_on`] returned it, was made and writes `written`.
    pub(crate) fn note_submitted(&self, replaced: &[Live], written: Live) {
        self.lock().live.replace(replaced, written);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Each change is a whole assignment or insertion, so a poisoned
        // lock still holds a consistent state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for AccelerationStructure {
    fn drop(&mut self) {
        let Ok(fns) = functions(self.device()) else {
            unreachable!("the structure was made through these functions");
        };
        // SAFETY: the last `Arc` is gone, so no list, set or top level uses
        // the structure; its buffer is freed after this, when it drops.
        unsafe { fns.destroy_acceleration_structure(self.raw, None) };
    }
}

/// The extension's functions, if acceleration structures are enabled.
pub(crate) fn functions(
    device: &DeviceShared,
) -> Result<&ash::khr::acceleration_structure::Device, AccelError> {
    if !device.has(Feature::ACCELERATION_STRUCTURE) {
        return Err(AccelError::NotEnabled);
    }
    device
        .extension_fns
        .acceleration_structure
        .as_ref()
        .ok_or(AccelError::NotEnabled)
}

/// The device's acceleration structure limits.
pub(crate) fn accel_limits(device: &DeviceShared) -> Result<AccelLimits, AccelError> {
    let properties = extension_properties::<vk::PhysicalDeviceAccelerationStructurePropertiesKHR>(
        device,
        ash::khr::acceleration_structure::NAME,
    )
    .ok_or(AccelError::NotEnabled)?;
    Ok(AccelLimits {
        max_geometries: properties.max_geometry_count,
        max_instances: properties.max_instance_count,
        max_primitives: properties.max_primitive_count,
        scratch_alignment: u64::from(
            properties.min_acceleration_structure_scratch_offset_alignment,
        ),
    })
}
