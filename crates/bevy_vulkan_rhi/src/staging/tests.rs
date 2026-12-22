//! Device tests for the staging ring and uploads.

use alloc::sync::Arc;
use core::time::Duration;
use std::sync::mpsc;
use std::time::Instant;

use ash::vk;

use super::{RingError, StagingError, StagingRing};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::gate::Gate;
use crate::commands::{CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::test_device;

const WAIT: Duration = Duration::from_secs(10);

fn buffer(allocator: &Arc<MemoryAllocator>, name: &str, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name,
        size: 256,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn uploads_to_a_buffer_and_an_image() {
    let Some(test) = test_device("uploads_to_a_buffer_and_an_image") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let ring = StagingRing::new(&allocator, &timeline, 1 << 16).unwrap();
    let target = buffer(&allocator, "target", MemoryUsage::DeviceLocal);
    let readback = buffer(&allocator, "readback", MemoryUsage::Readback);
    let usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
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

    let bytes: Vec<u8> = (0..64).collect();
    let texels: Vec<u8> = (0..64).map(|i| 255 - i).collect();
    let buffer_slice = ring.write(&bytes, 4, WAIT).unwrap();
    let image_slice = ring.write(&texels, 4, WAIT).unwrap();
    let range = full_range(&image);
    let layers = vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1);
    let region = vk::BufferImageCopy::default()
        .image_subresource(layers)
        .image_extent(extent);
    let mut pool = CommandPool::new(&timeline, "upload").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: barriers order each copy, and the image moves through layouts
    // in order.
    unsafe {
        recorder
            .upload_to_buffer(&buffer_slice, &target, 0)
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
            .upload_to_image(
                &image_slice,
                &image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                region,
            )
            .unwrap();
        recorder
            .buffer_barrier(&target, &[Access::TransferWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .image_barrier_on(
                &image,
                range,
                &[Access::TransferWrite],
                &[Access::TransferRead],
                Contents::Keep,
            )
            .unwrap();
        let copy = vk::BufferCopy {
            src_offset: 0,
            dst_offset: 0,
            size: 64,
        };
        recorder.copy_buffer(&target, &readback, &[copy]).unwrap();
        let to_second_half = vk::BufferImageCopy {
            buffer_offset: 64,
            ..region
        };
        recorder
            .copy_image_to_buffer(
                &image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                &readback,
                &[to_second_half],
            )
            .unwrap();
        recorder
            .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
    let list = recorder.finish().unwrap();
    drop((buffer_slice, image_slice));
    // SAFETY: no semaphores; the list is synchronized above.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    let mut read = [0_u8; 128];
    readback.map().unwrap().read(0, &mut read).unwrap();
    assert_eq!(&read[..64], bytes.as_slice());
    assert_eq!(&read[64..], texels.as_slice());
    drop((ring, readback, target, image, pool, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_full_ring_waits_for_the_gpu_then_times_out() {
    let Some(test) = test_device("a_full_ring_waits_for_the_gpu_then_times_out") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let ring = StagingRing::new(&allocator, &timeline, 256).unwrap();
    let target = buffer(&allocator, "target", MemoryUsage::DeviceLocal);
    assert!(matches!(
        ring.write(&[0; 300], 4, WAIT),
        Err(VulkanError::Staging(StagingError::Ring(
            RingError::TooLarge { .. }
        )))
    ));

    let held = ring.write(&[1; 200], 4, WAIT).unwrap();
    let unsubmitted = ring.write(&[2; 100], 4, Duration::ZERO);
    assert!(matches!(
        unsubmitted,
        Err(VulkanError::Staging(StagingError::NothingInFlight))
    ));

    let gate = Gate::new(&test);
    let mut pool = CommandPool::new(&timeline, "gated").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing else touches the target.
    unsafe { recorder.upload_to_buffer(&held, &target, 0) }.unwrap();
    drop(held);
    let list = recorder.finish().unwrap();
    // SAFETY: the gate's semaphore is a timeline the host signals below.
    let submission = unsafe { timeline.submit(vec![list], &[gate.wait_info()], &[]) }.unwrap();
    let blocked = ring.write(&[3; 100], 4, Duration::from_millis(50));
    assert!(matches!(
        blocked,
        Err(VulkanError::Staging(StagingError::Timeout(_)))
    ));

    gate.open();
    let freed = ring.write(&[4; 100], 4, WAIT).unwrap();
    assert_eq!(freed.offset(), 0);
    assert!(timeline.is_complete(submission).unwrap());
    drop((freed, ring, target, pool, timeline, gate, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_write_can_wait_without_a_limit() {
    let Some(test) = test_device("a_write_can_wait_without_a_limit") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let ring = StagingRing::new(&allocator, &timeline, 256).unwrap();
    let target = buffer(&allocator, "target", MemoryUsage::DeviceLocal);
    let held = ring.write(&[1; 200], 4, Duration::MAX).unwrap();
    let mut pool = CommandPool::new(&timeline, "upload").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing else touches the target.
    unsafe { recorder.upload_to_buffer(&held, &target, 0) }.unwrap();
    drop(held);
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    let freed = ring.write(&[2; 100], 4, Duration::MAX).unwrap();
    assert_eq!(freed.offset(), 0);
    drop((freed, ring, target, pool, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_waiting_write_doesnt_hold_up_other_threads() {
    let Some(test) = test_device("a_waiting_write_doesnt_hold_up_other_threads") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let ring = StagingRing::new(&allocator, &timeline, 256).unwrap();
    let target = buffer(&allocator, "target", MemoryUsage::DeviceLocal);
    let held = ring.write(&[1; 200], 4, WAIT).unwrap();
    let gate = Gate::new(&test);
    let mut pool = CommandPool::new(&timeline, "gated").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing else touches the target.
    unsafe { recorder.upload_to_buffer(&held, &target, 0) }.unwrap();
    drop(held);
    let list = recorder.finish().unwrap();
    // SAFETY: the gate's semaphore is a timeline the host signals below.
    unsafe { timeline.submit(vec![list], &[gate.wait_info()], &[]) }.unwrap();

    let (in_use, refused, elapsed, waited) = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| ring.write(&[2; 100], 4, Duration::from_secs(3)));
        // Long enough for the other thread to start waiting.
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        let in_use = ring.in_use();
        let refused = ring.write(&[3; 100], 4, Duration::ZERO);
        let elapsed = start.elapsed();
        gate.open();
        (in_use, refused, elapsed, waiting.join().unwrap())
    });
    assert!(elapsed < Duration::from_secs(1), "blocked for {elapsed:?}");
    assert_eq!(in_use, 200);
    assert!(matches!(
        refused,
        Err(VulkanError::Staging(StagingError::Timeout(Duration::ZERO)))
    ));
    assert_eq!(waited.unwrap().offset(), 0);
    drop((ring, target, pool, timeline, gate, allocator));
    test.finish();
}

/// Takes a while to drop, as freeing a lot of memory does, and says when
/// it starts.
struct SlowToDrop(mpsc::SyncSender<()>);

impl Drop for SlowToDrop {
    fn drop(&mut self) {
        // The test may have failed and stopped listening.
        let _ = self.0.send(());
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_write_waits_for_space_another_thread_is_releasing() {
    let Some(test) = test_device("a_write_waits_for_space_another_thread_is_releasing") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let ring = StagingRing::new(&allocator, &timeline, 256).unwrap();
    let target = buffer(&allocator, "target", MemoryUsage::DeviceLocal);
    let held = ring.write(&[1; 200], 4, WAIT).unwrap();
    let (dropping, started) = mpsc::sync_channel(1);
    let mut pool = CommandPool::new(&timeline, "released").unwrap();
    let mut recorder = pool.begin().unwrap();
    // Retained first, so it drops before the slice's space is freed.
    recorder.retain(Arc::new(SlowToDrop(dropping)));
    // SAFETY: nothing else touches the target.
    unsafe { recorder.upload_to_buffer(&held, &target, 0) }.unwrap();
    drop(held);
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());

    let (at_once, waited) = std::thread::scope(|scope| {
        scope.spawn(|| timeline.maintain(usize::MAX));
        started.recv_timeout(WAIT).unwrap();
        let at_once = ring.write(&[2; 100], 4, Duration::ZERO);
        (at_once, ring.write(&[3; 100], 4, WAIT))
    });
    assert!(matches!(
        at_once,
        Err(VulkanError::Staging(StagingError::Timeout(Duration::ZERO)))
    ));
    assert_eq!(waited.unwrap().offset(), 0);
    drop((ring, target, pool, timeline, allocator));
    test.finish();
}
