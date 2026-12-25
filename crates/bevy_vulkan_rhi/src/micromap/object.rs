//! An opacity micromap in a buffer of its own, which remembers how it was
//! last built, for copies and compaction. ash offers this extension's
//! commands only as raw function pointers, so each call here goes through
//! the loaded table.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use std::sync::{Mutex, PoisonError};

use ash::vk;

use super::rules::{check_build_flags, check_levels};
use super::{usage_counts, MicromapError, MicromapLimits, MicromapTriangle};
use crate::buffer::{Buffer, BufferDesc};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{Lifetime, MemoryAllocator, MemoryUsage};

/// An opacity micromap.
#[derive(Debug)]
pub struct Micromap {
    raw: vk::MicromapEXT,
    size: u64,
    /// The last recorded build or copy, if any.
    built: Mutex<Option<MicromapRecord>>,
    /// Last, so the micromap is destroyed before its storage.
    buffer: Arc<Buffer>,
}

/// What a micromap's last recorded build or copy left in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MicromapRecord {
    pub flags: vk::BuildMicromapFlagsEXT,
    /// How many triangles it holds; unknown after deserialization.
    pub triangles: Option<u64>,
}

/// What a micromap build needs: the micromap's size and its scratch
/// memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicromapSizes {
    /// Bytes the micromap needs.
    pub micromap: u64,
    /// Scratch bytes the build needs.
    pub build_scratch: u64,
}

impl Micromap {
    /// A micromap of `size` bytes, from [`micromap_build_sizes`] or a
    /// compacted size query.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        name: &str,
        size: u64,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let fns = functions(device)?;
        let buffer = Buffer::new(
            allocator,
            &BufferDesc {
                name,
                size,
                usage: vk::BufferUsageFlags::MICROMAP_STORAGE_EXT
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                memory: MemoryUsage::DeviceLocal,
                lifetime: Lifetime::General,
                priority: None,
            },
        )?;
        let info = vk::MicromapCreateInfoEXT::default()
            .buffer(buffer.raw())
            .size(size)
            .ty(vk::MicromapTypeEXT::OPACITY_MICROMAP);
        let mut raw = vk::MicromapEXT::null();
        // SAFETY: the buffer is new, has storage usage and holds `size`
        // bytes from offset 0; the info and handle outlive the call.
        unsafe { (fns.fp().create_micromap_ext)(fns.device(), &info, ptr::null(), &mut raw) }
            .result()
            .during("vkCreateMicromapEXT")?;
        let micromap = Arc::new(Self {
            raw,
            size,
            built: Mutex::new(None),
            buffer,
        });
        // SAFETY: the micromap was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(micromap)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::MicromapEXT {
        self.raw
    }

    /// The bytes it holds.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Whether `device` can deserialize a micromap serialized with
    /// `version`, the 32 bytes that start serialized data.
    pub fn is_compatible(device: &DeviceShared, version: &[u8; 32]) -> Result<bool, VulkanError> {
        let fns = functions(device)?;
        let info = vk::MicromapVersionInfoEXT::default().version_data(version);
        let mut compatibility = vk::AccelerationStructureCompatibilityKHR::default();
        // SAFETY: the info points at the 32 version bytes, alive for the
        // call, and the result is written to a local.
        unsafe {
            (fns.fp().get_device_micromap_compatibility_ext)(
                fns.device(),
                &info,
                &mut compatibility,
            );
        }
        Ok(compatibility == vk::AccelerationStructureCompatibilityKHR::COMPATIBLE)
    }

    /// The device it belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        self.buffer.device()
    }

    /// The last recorded build or copy, if one was recorded.
    pub(crate) fn built(&self) -> Option<MicromapRecord> {
        *self.built.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes a recorded build or copy.
    pub(crate) fn note_build(&self, record: MicromapRecord) {
        // A plain assignment, so a poisoned lock still holds a whole value.
        *self.built.lock().unwrap_or_else(PoisonError::into_inner) = Some(record);
    }
}

impl Drop for Micromap {
    fn drop(&mut self) {
        let Ok(fns) = functions(self.device()) else {
            unreachable!("the micromap was made through these functions");
        };
        // SAFETY: the last `Arc` is gone, so no list or structure build
        // uses the micromap; its buffer is freed after this, when it drops.
        unsafe { (fns.fp().destroy_micromap_ext)(fns.device(), self.raw, ptr::null()) };
    }
}

/// What a device build of a micromap of `triangles` with `flags` needs.
pub fn micromap_build_sizes(
    device: &DeviceShared,
    triangles: &[MicromapTriangle],
    flags: vk::BuildMicromapFlagsEXT,
) -> Result<MicromapSizes, VulkanError> {
    let fns = functions(device)?;
    check_build_flags(flags)?;
    check_levels(triangles, micromap_limits(device)?)?;
    let counts: Vec<vk::MicromapUsageEXT> = usage_counts(triangles);
    let info = vk::MicromapBuildInfoEXT::default()
        .ty(vk::MicromapTypeEXT::OPACITY_MICROMAP)
        .flags(flags)
        .usage_counts(&counts);
    let mut sizes = vk::MicromapBuildSizesInfoEXT::default();
    // SAFETY: the info and its usage counts outlive the call, and the
    // sizes are written to a local.
    unsafe {
        (fns.fp().get_micromap_build_sizes_ext)(
            fns.device(),
            vk::AccelerationStructureBuildTypeKHR::DEVICE,
            &info,
            &mut sizes,
        );
    }
    Ok(MicromapSizes {
        micromap: sizes.micromap_size,
        build_scratch: sizes.build_scratch_size,
    })
}

/// The extension's functions, if micromaps are enabled.
pub(crate) fn functions(
    device: &DeviceShared,
) -> Result<&ash::ext::opacity_micromap::Device, MicromapError> {
    if !device.has(Feature::MICROMAP) {
        return Err(MicromapError::NotEnabled);
    }
    device
        .extension_fns
        .opacity_micromap
        .as_ref()
        .ok_or(MicromapError::NotEnabled)
}

/// The device's micromap limits.
pub(crate) fn micromap_limits(device: &DeviceShared) -> Result<MicromapLimits, MicromapError> {
    let properties = extension_properties::<vk::PhysicalDeviceOpacityMicromapPropertiesEXT>(
        device,
        ash::ext::opacity_micromap::NAME,
    )
    .ok_or(MicromapError::NotEnabled)?;
    Ok(MicromapLimits {
        max_two_state_level: properties.max_opacity2_state_subdivision_level,
        max_four_state_level: properties.max_opacity4_state_subdivision_level,
    })
}
