//! Making sparse buffers and images: created with no memory, which binds
//! on a queue later.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::rules::{check_features, image_kind, within};
use super::support::{
    buffer_address_space, enabled_sparse_features, image_requirements,
    sparse_image_format_properties, SparseImageShape,
};
use super::{Backing, SparseError, SparseKind, SparseMemory, SparseUse};
use crate::buffer::{self, Buffer};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::image::{self, Image, ImageDesc, Tiling};
use crate::memory::MemoryAllocator;

impl Buffer {
    /// A sparse buffer of `size` bytes, with no memory bound yet.
    ///
    /// All of a device's sparse resources share one address space. A buffer
    /// that can't fit in it alone is refused, but the total isn't tracked.
    pub fn new_sparse(
        device: &Arc<DeviceShared>,
        name: &str,
        (size, usage): (u64, vk::BufferUsageFlags),
        use_: SparseUse,
    ) -> Result<Arc<Self>, VulkanError> {
        check_features(SparseKind::Buffer, use_, &enabled_sparse_features(device))?;
        if size == 0 {
            return Err(SparseError::Invalid("a buffer holds at least one byte").into());
        }
        within("a sparse buffer", size, buffer_address_space(device, usage))?;
        let flags = buffer_flags(use_);
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        let raw = buffer::create_raw(device, size, usage, flags, none, &[])?;
        // SAFETY: the buffer was just made on this device.
        let requirements = unsafe { device.raw().get_buffer_memory_requirements(raw) };
        let memory = SparseMemory::new(device, use_, requirements, Vec::new());
        let buffer = Self::from_parts(raw, (size, usage), Backing::Sparse(memory));
        // SAFETY: as above.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(buffer)
    }
}

impl Image {
    /// A sparse image as `desc` describes, with no memory bound yet. Its
    /// sparse flags come from `use_`; `desc.flags` can't hold any.
    pub fn new_sparse(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
        use_: SparseUse,
    ) -> Result<Arc<Self>, VulkanError> {
        if desc.flags.intersects(image::SPARSE_FLAGS) {
            return Err(
                SparseError::Invalid("an image's sparse flags come from its `SparseUse`").into(),
            );
        }
        let device = allocator.device();
        let kind = image_kind(desc.image_type, desc.samples, use_.residency)?;
        check_features(kind, use_, &enabled_sparse_features(device))?;
        let desc = ImageDesc {
            flags: desc.flags | image_flags(use_),
            ..*desc
        };
        image::check_support(allocator, &desc)?;
        if use_.residency && !resident_format(device, &desc)? {
            return Err(SparseError::Invalid("the format can't be sparse resident").into());
        }
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        let raw = Self::create_raw(device, &desc, Tiling::Optimal, none)?;
        // SAFETY: the image was just made on this device.
        let requirements = unsafe { device.raw().get_image_memory_requirements(raw) };
        let blocks = if use_.residency {
            image_requirements(device, raw)
        } else {
            Vec::new()
        };
        let memory = SparseMemory::new(device, use_, requirements, blocks);
        let image = Self::from_parts(
            raw,
            &desc,
            vk::ImageTiling::OPTIMAL,
            Backing::Sparse(memory),
        );
        // SAFETY: as above.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(image)
    }
}

fn buffer_flags(use_: SparseUse) -> vk::BufferCreateFlags {
    let mut flags = vk::BufferCreateFlags::SPARSE_BINDING;
    if use_.residency {
        flags |= vk::BufferCreateFlags::SPARSE_RESIDENCY;
    }
    if use_.aliased {
        flags |= vk::BufferCreateFlags::SPARSE_ALIASED;
    }
    flags
}

fn image_flags(use_: SparseUse) -> vk::ImageCreateFlags {
    let mut flags = vk::ImageCreateFlags::SPARSE_BINDING;
    if use_.residency {
        flags |= vk::ImageCreateFlags::SPARSE_RESIDENCY;
    }
    if use_.aliased {
        flags |= vk::ImageCreateFlags::SPARSE_ALIASED;
    }
    flags
}

/// Whether the device can make `desc`'s format sparse resident.
fn resident_format(device: &DeviceShared, desc: &ImageDesc<'_>) -> Result<bool, VulkanError> {
    let shape = SparseImageShape {
        format: desc.format,
        image_type: desc.image_type,
        samples: desc.samples,
        usage: desc.usage,
        tiling: vk::ImageTiling::OPTIMAL,
    };
    Ok(!sparse_image_format_properties(device, &shape)?.is_empty())
}
