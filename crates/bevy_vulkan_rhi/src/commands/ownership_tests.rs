//! Device tests for moving resources between queue families.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandPool, QueueTimeline, QueueTransfer};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::device_request::DeviceRequest;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_with};

const WAIT: Duration = Duration::from_secs(10);

fn buffer(allocator: &Arc<MemoryAllocator>, name: &str, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name,
        size: 128,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn moves_a_buffer_and_an_image_to_another_queue() {
    const TEST: &str = "moves_a_buffer_and_an_image_to_another_queue";
    let request = DeviceRequest {
        queue_roles: vec![QueueRole::Transfer],
        ..DeviceRequest::default()
    };
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let transfer = test.device.queue(QueueRole::Transfer).unwrap().slot();
    if test.device.graphics_queue().slot() == transfer {
        skip(TEST, &"both roles share a queue");
        return test.finish();
    }
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let uploads = QueueTimeline::new(&test.device, QueueRole::Transfer).unwrap();
    let graphics = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let data = buffer(&allocator, "data", MemoryUsage::DeviceLocal);
    let readback = buffer(&allocator, "readback", MemoryUsage::Readback);
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let extent = vk::Extent3D {
        width: 4,
        height: 4,
        depth: 1,
    };
    let image = Image::new(
        &allocator,
        &ImageDesc {
            extent,
            ..ImageDesc::new("texture", vk::Format::R8G8B8A8_UNORM, usage)
        },
    )
    .unwrap();
    let range = full_range(&image);
    let region = vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(extent);
    let buffer_move = QueueTransfer::new(
        &uploads,
        &graphics,
        &[Access::TransferWrite],
        &[Access::TransferRead],
    );
    let image_move = QueueTransfer {
        contents: Contents::Keep,
        ..buffer_move
    };

    let mut upload_pool = CommandPool::new(&uploads, "uploads").unwrap();
    let mut recorder = upload_pool.begin().unwrap();
    // SAFETY: the fill and the copy into the image are ordered by the
    // barrier between them; release barriers end the upload queue's use.
    unsafe {
        recorder.fill_buffer(&data, 0, 128, 0x0d0c_0b0a).unwrap();
        recorder
            .buffer_barrier(&data, &[Access::TransferWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .image_barrier_on(
                &image,
                range,
                &[],
                &[Access::TransferWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder
            .copy_buffer_to_image(
                &data,
                &image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            )
            .unwrap();
        recorder.release_buffer(&data, &buffer_move).unwrap();
        recorder.release_image(&image, range, &image_move).unwrap();
    }
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores to wait on; the graphics queue waits below.
    let uploaded = unsafe { uploads.submit(vec![list], &[], &[]) }.unwrap();

    let mut graphics_pool = CommandPool::new(&graphics, "graphics").unwrap();
    let mut recorder = graphics_pool.begin().unwrap();
    let to_second_half = vk::BufferImageCopy {
        buffer_offset: 64,
        ..region
    };
    // SAFETY: the acquires pair with the releases above, and the submission
    // waits for the upload's timeline value.
    unsafe {
        recorder.acquire_buffer(&data, &buffer_move).unwrap();
        recorder.acquire_image(&image, range, &image_move).unwrap();
        let copy = vk::BufferCopy {
            src_offset: 0,
            dst_offset: 0,
            size: 64,
        };
        recorder.copy_buffer(&data, &readback, &[copy]).unwrap();
        recorder
            .copy_image_to_buffer(
                &image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                &readback,
                &[to_second_half],
            )
            .unwrap();
    }
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    let wait = [vk::SemaphoreSubmitInfo::default()
        .semaphore(uploads.semaphore())
        .value(uploaded.value())
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
    // SAFETY: the wait is on the upload timeline's own value.
    let submission = unsafe { graphics.submit(vec![list], &wait, &[]) }.unwrap();
    assert!(graphics.wait(submission, WAIT).unwrap());
    let mut bytes = [0_u8; 128];
    readback.map().unwrap().read(0, &mut bytes).unwrap();
    assert!(
        bytes.chunks(4).all(|word| word == [10, 11, 12, 13]),
        "{bytes:?}"
    );
    graphics.maintain(usize::MAX);
    uploads.maintain(usize::MAX);
    drop((
        data,
        readback,
        image,
        upload_pool,
        graphics_pool,
        uploads,
        graphics,
        allocator,
    ));
    test.finish();
}
