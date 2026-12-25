//! Buffer and texture usages from `wgpu-types` to Vulkan.

use ash::vk;
use bevy_vulkan_rhi::image::format::aspects;
use bevy_vulkan_rhi::memory::MemoryUsage;
use wgpu_types as wgt;

use super::AdapterError;

/// The Vulkan usage for `usages`, and where the buffer's memory lives:
/// host-readable for `MAP_READ`, host-writable for `MAP_WRITE`, device-local
/// otherwise.
pub fn buffer_usage(
    usages: wgt::BufferUsages,
) -> Result<(vk::BufferUsageFlags, MemoryUsage), AdapterError> {
    let pairs = [
        (
            wgt::BufferUsages::COPY_SRC,
            vk::BufferUsageFlags::TRANSFER_SRC,
        ),
        (
            wgt::BufferUsages::COPY_DST,
            vk::BufferUsageFlags::TRANSFER_DST,
        ),
        (wgt::BufferUsages::INDEX, vk::BufferUsageFlags::INDEX_BUFFER),
        (
            wgt::BufferUsages::VERTEX,
            vk::BufferUsageFlags::VERTEX_BUFFER,
        ),
        (
            wgt::BufferUsages::UNIFORM,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        ),
        (
            wgt::BufferUsages::STORAGE,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        ),
        (
            wgt::BufferUsages::INDIRECT,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
        ),
        // Query results are copied into the buffer.
        (
            wgt::BufferUsages::QUERY_RESOLVE,
            vk::BufferUsageFlags::TRANSFER_DST,
        ),
    ];
    let flags = pairs
        .iter()
        .filter(|(wgpu, _)| usages.contains(*wgpu))
        .fold(vk::BufferUsageFlags::empty(), |flags, (_, vulkan)| {
            flags | *vulkan
        });
    let memory = match (
        usages.contains(wgt::BufferUsages::MAP_READ),
        usages.contains(wgt::BufferUsages::MAP_WRITE),
    ) {
        (true, true) => {
            return Err(AdapterError::Invalid(
                "a buffer maps for reading or writing, not both",
            ))
        }
        (true, false) => MemoryUsage::Readback,
        (false, true) => MemoryUsage::Upload,
        (false, false) => MemoryUsage::DeviceLocal,
    };
    Ok((flags, memory))
}

/// The Vulkan usage for `usages` on an image of `format`; render
/// attachments are color or depth-stencil by the format's aspects.
pub fn texture_usage(usages: wgt::TextureUsages, format: vk::Format) -> vk::ImageUsageFlags {
    let depth_or_stencil = vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
    let attachment = if aspects(format).intersects(depth_or_stencil) {
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
    } else {
        vk::ImageUsageFlags::COLOR_ATTACHMENT
    };
    let pairs = [
        (
            wgt::TextureUsages::COPY_SRC,
            vk::ImageUsageFlags::TRANSFER_SRC,
        ),
        (
            wgt::TextureUsages::COPY_DST,
            vk::ImageUsageFlags::TRANSFER_DST,
        ),
        (
            wgt::TextureUsages::TEXTURE_BINDING,
            vk::ImageUsageFlags::SAMPLED,
        ),
        (
            wgt::TextureUsages::STORAGE_BINDING,
            vk::ImageUsageFlags::STORAGE,
        ),
        (
            wgt::TextureUsages::STORAGE_ATOMIC,
            vk::ImageUsageFlags::STORAGE,
        ),
        (wgt::TextureUsages::RENDER_ATTACHMENT, attachment),
        (
            wgt::TextureUsages::TRANSIENT_ATTACHMENT,
            vk::ImageUsageFlags::TRANSIENT_ATTACHMENT,
        ),
    ];
    pairs
        .iter()
        .filter(|(wgpu, _)| usages.contains(*wgpu))
        .fold(vk::ImageUsageFlags::empty(), |flags, (_, vulkan)| {
            flags | *vulkan
        })
}
