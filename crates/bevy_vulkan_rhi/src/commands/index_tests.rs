//! Device tests for index buffer binding and rendering-area granularity.

use alloc::sync::Arc;

use ash::vk;

use super::{rendering_area_granularity, CommandError, CommandPool, IndexType, QueueTimeline};
use crate::buffer::{Buffer, BufferDesc};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, test_device_offering, TestDevice};

fn indices(test: &TestDevice, usage: vk::BufferUsageFlags) -> (Arc<MemoryAllocator>, Arc<Buffer>) {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let desc = BufferDesc {
        name: "indices",
        size: 256,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&allocator, &desc).unwrap();
    (allocator, buffer)
}

/// A device with `maintenance5` on.
fn maintenance5_device(name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest {
        extensions: vec![ash::khr::maintenance5::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceMaintenance5FeaturesKHR| f.maintenance5(true));
    test_device_offering(name, &request)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn index_buffer_sizes_hold_whole_indices_inside_the_buffer() {
    let name = "index_buffer_sizes_hold_whole_indices_inside_the_buffer";
    let Some(test) = maintenance5_device(name) else {
        return;
    };
    let (allocator, buffer) = indices(&test, vk::BufferUsageFlags::INDEX_BUFFER);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "index sizes").unwrap();
    let mut recorder = pool.begin().unwrap();
    for (size, index_type) in [(3, IndexType::U16), (6, IndexType::U32)] {
        let partial = recorder.bind_index_buffer(&buffer, 0, Some(size), index_type);
        assert!(
            matches!(
                partial,
                Err(VulkanError::Command(CommandError::Misaligned(
                    "index buffer sizes are multiples of the index size"
                )))
            ),
            "{size} bytes of {index_type:?}: {partial:?}"
        );
    }
    let at_the_end = recorder.bind_index_buffer(&buffer, 256, Some(0), IndexType::U16);
    assert!(
        matches!(
            at_the_end,
            Err(VulkanError::Command(CommandError::OutOfRange {
                offset: 256,
                buffer_size: 256,
                ..
            }))
        ),
        "{at_the_end:?}"
    );
    recorder
        .bind_index_buffer(&buffer, 254, Some(0), IndexType::U16)
        .unwrap();
    drop(recorder.finish().unwrap());
    drop((buffer, pool, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn binds_index_buffers_with_sizes_through_maintenance5() {
    let name = "binds_index_buffers_with_sizes_through_maintenance5";
    let Some(test) = maintenance5_device(name) else {
        return;
    };
    let (allocator, buffer) = indices(&test, vk::BufferUsageFlags::INDEX_BUFFER);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "indices").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder
        .bind_index_buffer(&buffer, 64, Some(128), IndexType::U32)
        .unwrap();
    recorder
        .bind_index_buffer(&buffer, 2, None, IndexType::U16)
        .unwrap();
    let past_end = recorder.bind_index_buffer(&buffer, 128, Some(256), IndexType::U32);
    assert!(matches!(
        past_end,
        Err(VulkanError::Command(CommandError::OutOfRange { .. }))
    ));
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores; the list only binds state.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline
        .wait(submission, core::time::Duration::from_secs(10))
        .unwrap());

    let none = vk::Format::UNDEFINED;
    let color = [vk::Format::R8G8B8A8_UNORM];
    let depth = vk::Format::D32_SFLOAT;
    for (view_mask, colors, depth) in [
        (0, &color[..], none),
        (0, &[], depth),
        (0b11, &color, depth),
    ] {
        let granularity =
            rendering_area_granularity(&test.device, view_mask, colors, depth, none).unwrap();
        assert!(
            granularity.width >= 1 && granularity.height >= 1,
            "{granularity:?}"
        );
    }
    let max = test.device.limits().max_color_attachments as usize;
    let formats = vec![vk::Format::R8G8B8A8_UNORM; max + 1];
    let of_colors =
        |count: usize| rendering_area_granularity(&test.device, 0, &formats[..count], none, none);
    assert!(of_colors(max).is_some());
    assert_eq!(of_colors(max + 1), None);
    timeline.maintain(usize::MAX);
    drop((buffer, pool, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_bind_no_vertex_buffers() {
    let Some(test) = test_device("refuses_to_bind_no_vertex_buffers") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "empty binds").unwrap();
    let mut recorder = pool.begin().unwrap();
    let binds = [
        recorder.bind_vertex_buffers(0, &[]),
        recorder.bind_vertex_buffers_with_strides(0, &[]),
    ];
    for bound in binds {
        assert!(
            matches!(
                bound,
                Err(VulkanError::Command(CommandError::Invalid(
                    "bind at least one vertex buffer"
                )))
            ),
            "{bound:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn checks_index_buffer_bindings() {
    let Some(test) = test_device("checks_index_buffer_bindings") else {
        return;
    };
    let (allocator, buffer) = indices(&test, vk::BufferUsageFlags::INDEX_BUFFER);
    let (_, vertex_only) = indices(&test, vk::BufferUsageFlags::VERTEX_BUFFER);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "checks").unwrap();
    let mut recorder = pool.begin().unwrap();
    let cases = [
        (
            recorder.bind_index_buffer(&buffer, 0, Some(64), IndexType::U32),
            "a size needs maintenance5",
        ),
        (
            recorder.bind_index_buffer(&buffer, 2, None, IndexType::U32),
            "offset not a multiple of 4",
        ),
        (
            recorder.bind_index_buffer(&vertex_only, 0, None, IndexType::U16),
            "missing INDEX_BUFFER",
        ),
    ];
    assert!(
        matches!(
            cases[0].0,
            Err(VulkanError::Command(CommandError::NeedsExtension(
                "VK_KHR_maintenance5"
            )))
        ),
        "{}",
        cases[0].1
    );
    assert!(
        matches!(
            cases[1].0,
            Err(VulkanError::Command(CommandError::Misaligned(_)))
        ),
        "{}",
        cases[1].1
    );
    assert!(
        matches!(
            cases[2].0,
            Err(VulkanError::Command(CommandError::MissingUsage(
                "INDEX_BUFFER"
            )))
        ),
        "{}",
        cases[2].1
    );
    recorder
        .bind_index_buffer(&buffer, 4, None, IndexType::U32)
        .unwrap();
    let none = vk::Format::UNDEFINED;
    assert_eq!(
        rendering_area_granularity(&test.device, 0, &[], none, none),
        None
    );
    drop(recorder.finish().unwrap());
    drop((buffer, vertex_only, pool, timeline, allocator));
    test.finish();
}
