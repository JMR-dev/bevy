//! Device tests that one queue's lists, submissions and transfers are
//! refused on another queue: of the same device, or of another one.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::queue_rules_tests::separate_queue;
use super::{CommandError, CommandList, CommandPool, QueueTimeline, QueueTransfer, SecondaryUsage};
use crate::barrier::Access;
use crate::buffer::Buffer;
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::MemoryUsage;
use crate::pipeline::triangle_scene::submit_and_wait;
use crate::queue_selection::QueueRole;
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

/// Checks `refused` names another timeline's list or submission.
fn assert_wrong_timeline<T: core::fmt::Debug>(refused: Result<T, VulkanError>) {
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::WrongTimeline))
        ),
        "{refused:?}"
    );
}

/// An empty primary list for `timeline`.
fn empty_list(timeline: &Arc<QueueTimeline>) -> CommandList {
    let mut pool = CommandPool::new(timeline, "empty").unwrap();
    pool.begin().unwrap().finish().unwrap()
}

/// Checks `own` refuses a list, a secondary list and a submission that
/// `other` made, and still takes its own.
fn check_refuses(own: &Arc<QueueTimeline>, other: &Arc<QueueTimeline>) {
    let mixed = vec![empty_list(own), empty_list(other)];
    // SAFETY: empty lists, no semaphores.
    assert_wrong_timeline(unsafe { own.submit(mixed, &[], &[]) });

    // SAFETY: as above.
    let foreign = unsafe { other.submit(vec![empty_list(other)], &[], &[]) }.unwrap();
    assert_wrong_timeline(own.is_complete(foreign));
    assert_wrong_timeline(own.wait(foreign, Duration::ZERO));

    let mut secondaries = CommandPool::new(other, "secondary").unwrap();
    let secondary = secondaries.begin_secondary(&SecondaryUsage::Standalone);
    let secondary = secondary.unwrap().finish().unwrap();
    let mut pool = CommandPool::new(own, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is empty, and refused.
    assert_wrong_timeline(unsafe { recorder.execute_commands(vec![secondary]) });
    submit_and_wait(own, recorder.finish().unwrap());

    assert!(other.wait(foreign, Duration::from_secs(10)).unwrap());
    other.maintain(usize::MAX);
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_queue_refuses_lists_and_submissions_of_another_family() {
    let test_name = "a_queue_refuses_lists_and_submissions_of_another_family";
    let Some((test, transfer)) = separate_queue(test_name, QueueRole::Transfer, GRAPHICS) else {
        return;
    };
    let graphics = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    check_refuses(&graphics, &transfer);
    check_refuses(&transfer, &graphics);
    drop((graphics, transfer));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_queue_refuses_another_devices_lists_and_submissions() {
    let test_name = "a_queue_refuses_another_devices_lists_and_submissions";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let timeline =
        |device: &Arc<DeviceShared>| QueueTimeline::new(device, QueueRole::Graphics).unwrap();
    let own = timeline(&test.device);
    let foreign = timeline(&test.another_device());
    check_refuses(&own, &foreign);
    check_refuses(&foreign, &own);
    drop((own, foreign));
    test.finish();
}

/// Whether `timeline`'s queue records each half of `transfer`: the
/// buffer's release and acquire, then the image's. Any refusal must be for
/// the queue's family.
fn halves_recorded(
    timeline: &Arc<QueueTimeline>,
    transfer: &QueueTransfer<'_>,
    (buffer, image): (&Arc<Buffer>, &Arc<Image>),
) -> [bool; 4] {
    let mut pool = CommandPool::new(timeline, "halves").unwrap();
    let mut recorder = pool.begin().unwrap();
    let range = full_range(image);
    // SAFETY: the list is never submitted.
    let halves = unsafe {
        [
            recorder.release_buffer(buffer, transfer),
            recorder.acquire_buffer(buffer, transfer),
            recorder.release_image(image, range, transfer),
            recorder.acquire_image(image, range, transfer),
        ]
    };
    drop(recorder.finish().unwrap());
    halves.map(|half| match half {
        Ok(()) => true,
        Err(VulkanError::Command(CommandError::WrongQueueFamily)) => false,
        Err(error) => panic!("refused for another reason: {error}"),
    })
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn each_half_of_a_transfer_records_on_its_own_family() {
    let test_name = "each_half_of_a_transfer_records_on_its_own_family";
    let Some((test, source)) = separate_queue(test_name, QueueRole::Transfer, GRAPHICS) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let destination = &fixture.timeline;
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let buffer = fixture.buffer(&[0; 16], usage, MemoryUsage::Upload);
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc::new("moved", vk::Format::R8G8B8A8_UNORM, usage);
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let moved = (&buffer, &image);

    let (before, after) = ([Access::TransferWrite], [Access::TransferRead]);
    let transfer = QueueTransfer::new(&source, destination, &before, &after);
    let releases = [true, false, true, false];
    assert_eq!(halves_recorded(&source, &transfer, moved), releases);
    let acquires = [false, true, false, true];
    assert_eq!(halves_recorded(destination, &transfer, moved), acquires);
    drop((buffer, image, source, fixture));
    test.finish();
}
