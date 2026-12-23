//! Device tests for changing memory priorities and for requirements asked
//! before a resource exists.

use ash::vk;

use super::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::CommandError;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc};
use crate::test_support::{test_device, test_device_offering};

fn buffer_desc(size: u64, priority: Option<f32>) -> BufferDesc<'static> {
    BufferDesc {
        name: "memory",
        size,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority,
    }
}

/// Small blocks, and memory of its own for anything of 1 MiB or more.
const CONFIG: AllocatorConfig = AllocatorConfig {
    device_block_size: 4 << 20,
    host_block_size: 4 << 20,
    transient_block_size: 4 << 20,
    dedicated_threshold: 1 << 20,
};

#[test]
#[ignore = "needs a Vulkan device"]
fn changes_the_priority_of_memory_a_resource_owns() {
    let mut request = DeviceRequest {
        extensions: alloc::vec![
            ash::ext::memory_priority::NAME,
            ash::ext::pageable_device_local_memory::NAME,
        ],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceMemoryPriorityFeaturesEXT| f.memory_priority(true));
    request.features.enable(
        |f: vk::PhysicalDevicePageableDeviceLocalMemoryFeaturesEXT| {
            f.pageable_device_local_memory(true)
        },
    );
    const TEST: &str = "changes_the_priority_of_memory_a_resource_owns";
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, CONFIG).unwrap();
    let owned = Buffer::new(&allocator, &buffer_desc(2 << 20, Some(0.5))).unwrap();
    let owned_memory = owned.memory().unwrap();
    owned_memory.set_priority(1.0).unwrap();
    owned_memory.set_priority(0.0).unwrap();
    assert!(matches!(
        owned_memory.set_priority(1.5),
        Err(VulkanError::Memory(MemoryError::InvalidPriority(_)))
    ));
    let shared = Buffer::new(&allocator, &buffer_desc(256, None)).unwrap();
    assert!(matches!(
        shared.memory().unwrap().set_priority(1.0),
        Err(VulkanError::Memory(MemoryError::SharedMemory))
    ));
    drop((owned, shared, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_to_allocate_with_a_priority_out_of_range() {
    let mut request = DeviceRequest {
        extensions: alloc::vec![
            ash::ext::memory_priority::NAME,
            ash::khr::external_memory_fd::NAME,
        ],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceMemoryPriorityFeaturesEXT| f.memory_priority(true));
    const TEST: &str = "refuses_to_allocate_with_a_priority_out_of_range";
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, CONFIG).unwrap();
    let opaque_fd = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
    for priority in [-0.1, 5.0, f32::NAN] {
        let desc = buffer_desc(2 << 20, Some(priority));
        for refused in [
            Buffer::new(&allocator, &desc),
            Buffer::new_exportable(&allocator, &desc, opaque_fd),
        ] {
            assert!(
                matches!(
                    refused,
                    Err(VulkanError::Memory(MemoryError::InvalidPriority(_)))
                ),
                "{priority}: {refused:?}"
            );
        }
    }
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn changing_priorities_needs_pageable_memory() {
    let Some(test) = test_device("changing_priorities_needs_pageable_memory") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, CONFIG).unwrap();
    let owned = Buffer::new(&allocator, &buffer_desc(2 << 20, None)).unwrap();
    assert!(matches!(
        owned.memory().unwrap().set_priority(1.0),
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(_)))
    ));
    drop((owned, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn requirements_are_known_before_the_resource_exists() {
    let Some(test) = test_device("requirements_are_known_before_the_resource_exists") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, CONFIG).unwrap();
    let desc = buffer_desc(1000, None);
    let expected = Buffer::requirements(&allocator, &desc).unwrap();
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    assert!(expected.memory.size >= desc.size);
    assert_eq!(expected.memory.size, buffer.memory().unwrap().size());

    let image_desc = ImageDesc {
        extent: vk::Extent3D {
            width: 256,
            height: 128,
            depth: 1,
        },
        ..ImageDesc::new(
            "image",
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        )
    };
    let expected = Image::requirements(&allocator, &image_desc).unwrap();
    let image = Image::new(&allocator, &image_desc).unwrap();
    assert!(expected.memory.size >= 256 * 128 * 4);
    assert_eq!(expected.memory.size, image.memory().unwrap().size());

    let unsupported = ImageDesc {
        mip_levels: 99,
        ..image_desc
    };
    assert!(Image::requirements(&allocator, &unsupported).is_err());
    drop((buffer, image, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn requirements_refuse_the_buffers_making_one_does() {
    let Some(test) = test_device("requirements_refuse_the_buffers_making_one_does") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, CONFIG).unwrap();
    let valid = buffer_desc(1000, None);
    let used_for = |usage| BufferDesc { usage, ..valid };
    let too_large = test.device.max_buffer_size().saturating_add(1);
    let refusals = [
        (buffer_desc(0, None), "a buffer holds at least one byte"),
        (
            buffer_desc(too_large, None),
            "gpu-allocator: Invalid AllocationCreateDesc",
        ),
        (
            used_for(vk::BufferUsageFlags::empty()),
            "the resource was not created with any usage",
        ),
        (
            used_for(vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR),
            "Buffer::for_video makes buffers with video usages",
        ),
    ];
    for (desc, reason) in refusals {
        let measured = Buffer::requirements(&allocator, &desc).map(drop);
        let made = Buffer::new(&allocator, &desc).map(drop);
        for refused in [measured, made] {
            let why = refused.unwrap_err().to_string();
            assert_eq!(why, reason, "{desc:?}");
        }
    }
    drop(allocator);
    test.finish();
}

/// Both sizes end between two multiples of any real atom size, in a
/// `VkDeviceMemory` that ends with the buffer.
#[test]
#[ignore = "needs a Vulkan device"]
fn flushes_all_of_a_buffer_with_memory_of_its_own() {
    let Some(test) = test_device("flushes_all_of_a_buffer_with_memory_of_its_own") else {
        return;
    };
    let larger_than_a_block = AllocatorConfig {
        dedicated_threshold: 64 << 20,
        ..CONFIG
    };
    for (config, size) in [
        (CONFIG, (1 << 20) + 4),
        (larger_than_a_block, (4 << 20) + 4),
    ] {
        let allocator = MemoryAllocator::new(&test.device, config).unwrap();
        let desc = BufferDesc {
            memory: MemoryUsage::Upload,
            ..buffer_desc(size, None)
        };
        let buffer = Buffer::new(&allocator, &desc).unwrap();
        let mapping = buffer.map().unwrap();
        let needed = Buffer::requirements(&allocator, &desc).unwrap().memory.size;
        assert_eq!(mapping.len(), needed);
        mapping.flush(0, mapping.len()).unwrap();
        mapping.invalidate(0, mapping.len()).unwrap();
    }
    test.finish();
}
