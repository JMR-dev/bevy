//! What memory a resource needs, asked of the resource or, before it
//! exists, of its description.

use alloc::sync::Arc;

use ash::vk;

use super::{DedicatedRequirements, MemoryAllocator};
use crate::buffer::{self, Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::image::{check_support, check_whole, with_create_info, Image, ImageDesc, Tiling};
use crate::video::capabilities::check_image_profiles;

/// The memory a buffer or image needs.
#[derive(Clone, Copy, Debug)]
pub struct ResourceRequirements {
    /// Its size, alignment and allowed memory types.
    pub memory: vk::MemoryRequirements,
    /// Whether it wants memory of its own.
    pub dedicated: DedicatedRequirements,
}

impl ResourceRequirements {
    /// The requirements `query` writes, with the dedicated allocation
    /// requirements chained.
    pub(crate) fn from_query(query: impl FnOnce(&mut vk::MemoryRequirements2<'_>)) -> Self {
        let mut dedicated = vk::MemoryDedicatedRequirements::default();
        let mut requirements = vk::MemoryRequirements2::default().push_next(&mut dedicated);
        query(&mut requirements);
        let memory = requirements.memory_requirements;
        Self {
            memory,
            dedicated: DedicatedRequirements {
                prefers: dedicated.prefers_dedicated_allocation == vk::TRUE,
                requires: dedicated.requires_dedicated_allocation == vk::TRUE,
            },
        }
    }
}

impl Buffer {
    /// The memory a buffer made from `desc` would need, without making it.
    /// Fails, as making it would, when `desc` breaks a rule.
    pub fn requirements(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
    ) -> Result<ResourceRequirements, VulkanError> {
        buffer::check_creation(allocator.device(), desc.size, desc.usage, &[])?;
        let flags = vk::BufferCreateFlags::empty();
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        let query = |info: &vk::BufferCreateInfo<'_>| {
            let query = vk::DeviceBufferMemoryRequirements::default().create_info(info);
            let device = allocator.device().raw();
            ResourceRequirements::from_query(|out| {
                // SAFETY: the create info is one this crate makes buffers with.
                unsafe { device.get_device_buffer_memory_requirements(&query, out) };
            })
        };
        let (size, usage) = (desc.size, desc.usage);
        Ok(buffer::with_create_info(
            size,
            usage,
            flags,
            none,
            &[],
            query,
        ))
    }
}

impl Image {
    /// The memory an image made from `desc` would need, without making it.
    /// Fails, as making it would, when the device doesn't support `desc`.
    pub fn requirements(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
    ) -> Result<ResourceRequirements, VulkanError> {
        check_whole(allocator.device(), desc)?;
        check_support(allocator, desc)?;
        check_image_profiles(
            allocator.device(),
            desc.usage,
            desc.flags,
            desc.video_profiles,
        )?;
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        Ok(with_create_info(desc, Tiling::Optimal, none, |info| {
            let query = vk::DeviceImageMemoryRequirements::default().create_info(info);
            let device = allocator.device().raw();
            ResourceRequirements::from_query(|out| {
                // SAFETY: the description is supported, and the tiling is
                // optimal rather than a DRM format modifier.
                unsafe { device.get_device_image_memory_requirements(&query, out) };
            })
        }))
    }
}
