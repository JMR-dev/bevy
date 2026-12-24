//! Unit tests for buffer and texture usage conversions.

use ash::vk;
use bevy_vulkan_rhi::memory::MemoryUsage;
use wgpu_types as wgt;

use super::usage::{buffer_usage, texture_usage};
use super::AdapterError;

#[test]
fn buffer_usages_map_flags_and_memory() {
    let (flags, memory) = buffer_usage(
        wgt::BufferUsages::VERTEX | wgt::BufferUsages::INDEX | wgt::BufferUsages::COPY_DST,
    )
    .unwrap();
    assert_eq!(
        flags,
        vk::BufferUsageFlags::VERTEX_BUFFER
            | vk::BufferUsageFlags::INDEX_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
    );
    assert_eq!(memory, MemoryUsage::DeviceLocal);

    let (flags, memory) =
        buffer_usage(wgt::BufferUsages::MAP_READ | wgt::BufferUsages::COPY_DST).unwrap();
    assert_eq!(
        (flags, memory),
        (vk::BufferUsageFlags::TRANSFER_DST, MemoryUsage::Readback)
    );
    let (_, memory) =
        buffer_usage(wgt::BufferUsages::MAP_WRITE | wgt::BufferUsages::COPY_SRC).unwrap();
    assert_eq!(memory, MemoryUsage::Upload);

    let (flags, _) = buffer_usage(
        wgt::BufferUsages::QUERY_RESOLVE
            | wgt::BufferUsages::INDIRECT
            | wgt::BufferUsages::STORAGE
            | wgt::BufferUsages::UNIFORM,
    )
    .unwrap();
    let expected = vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::INDIRECT_BUFFER
        | vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::UNIFORM_BUFFER;
    assert_eq!(flags, expected);

    let both = wgt::BufferUsages::MAP_READ | wgt::BufferUsages::MAP_WRITE;
    assert!(matches!(buffer_usage(both), Err(AdapterError::Invalid(_))));
}

#[test]
fn render_attachments_follow_the_format() {
    let usage = wgt::TextureUsages::RENDER_ATTACHMENT | wgt::TextureUsages::TEXTURE_BINDING;
    assert_eq!(
        texture_usage(usage, vk::Format::R8G8B8A8_UNORM),
        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED
    );
    assert_eq!(
        texture_usage(usage, vk::Format::D32_SFLOAT),
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED
    );
}

#[test]
fn texture_usages_map_bit_by_bit() {
    let usage = wgt::TextureUsages::COPY_SRC
        | wgt::TextureUsages::COPY_DST
        | wgt::TextureUsages::STORAGE_BINDING
        | wgt::TextureUsages::STORAGE_ATOMIC
        | wgt::TextureUsages::TRANSIENT_ATTACHMENT;
    let expected = vk::ImageUsageFlags::TRANSFER_SRC
        | vk::ImageUsageFlags::TRANSFER_DST
        | vk::ImageUsageFlags::STORAGE
        | vk::ImageUsageFlags::TRANSIENT_ATTACHMENT;
    assert_eq!(texture_usage(usage, vk::Format::R32_UINT), expected);
}
