//! Device tests for events.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandError, CommandPool, Event, EventDependency, QueueTimeline};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::triangle_scene::{area, submit_and_wait};
use crate::queue_selection::QueueRole;
use crate::test_support::{skip_under_gpu_assisted, test_device, test_device_pair};

fn buffer(allocator: &Arc<MemoryAllocator>, name: &str, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name,
        size: 64,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn orders_work_split_by_an_event() {
    let Some(test) = test_device("orders_work_split_by_an_event") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let source = buffer(&allocator, "source", MemoryUsage::DeviceLocal);
    let readback = buffer(&allocator, "readback", MemoryUsage::Readback);
    let event = Event::new(&test.device, "split", false).unwrap();
    let dependency =
        EventDependency::memory(&[Access::TransferWrite], &[Access::TransferRead]).unwrap();
    let mut pool = CommandPool::new(&timeline, "events").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the event orders the fill before the copy; the final barrier
    // orders the copy before the host read.
    unsafe {
        recorder.fill_buffer(&source, 0, 64, 0x0403_0201).unwrap();
        recorder.set_event(&event, &dependency).unwrap();
        recorder.wait_event(&event, &dependency).unwrap();
        let copy = vk::BufferCopy {
            src_offset: 0,
            dst_offset: 0,
            size: 64,
        };
        recorder.copy_buffer(&source, &readback, &[copy]).unwrap();
    }
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    assert!(event.is_set().unwrap());
    // The wait above is all Vulkan needs. Validation layer 1.4.363 can still
    // hold the event as in use just after it, which an idle device rules out.
    // SAFETY: no other thread uses the device.
    unsafe { test.device.raw().device_wait_idle() }.unwrap();
    // SAFETY: the one list that waits on the event has finished.
    unsafe { event.reset() }.unwrap();
    assert!(!event.is_set().unwrap());
    // SAFETY: as above.
    unsafe { event.set() }.unwrap();
    assert!(event.is_set().unwrap());
    let mut bytes = [0_u8; 64];
    readback.map().unwrap().read(0, &mut bytes).unwrap();
    assert!(
        bytes.chunks(4).all(|word| word == [1, 2, 3, 4]),
        "{bytes:?}"
    );
    timeline.maintain(usize::MAX);
    drop((event, source, readback, pool, timeline, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn two_threads_change_one_event() {
    let Some(test) = test_device("two_threads_change_one_event") else {
        return;
    };
    let event = Event::new(&test.device, "shared", false).unwrap();
    let change = || {
        for _ in 0..20_000 {
            // SAFETY: no list waits on the event.
            unsafe { event.set() }.unwrap();
            event.is_set().unwrap();
            // SAFETY: as above.
            unsafe { event.reset() }.unwrap();
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(change);
        scope.spawn(change);
    });
    drop(event);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn device_only_events_refuse_host_access() {
    let Some(test) = test_device("device_only_events_refuse_host_access") else {
        return;
    };
    let event = Event::new(&test.device, "device only", true).unwrap();
    // SAFETY: no list waits on the event.
    let (set, reset) = unsafe { (event.set(), event.reset()) };
    for result in [event.is_set().map(|_| ()), set, reset] {
        assert!(matches!(
            result,
            Err(VulkanError::Command(CommandError::DeviceOnlyEvent))
        ));
    }
    assert!(EventDependency::memory(&[Access::TransferWrite, Access::TransferRead], &[]).is_err());
    drop(event);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_set_events_for_device_work_only() {
    let test_name = "lists_set_events_for_device_work_only";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let event = Event::new(&test.device, "with the host", false).unwrap();
    let mut pool = CommandPool::new(&timeline, "events").unwrap();
    let mut recorder = pool.begin().unwrap();
    let to_host = EventDependency::memory(&[Access::TransferWrite], &[Access::HostRead]).unwrap();
    let from_host = EventDependency::memory(&[Access::HostWrite], &[Access::TransferRead]).unwrap();
    for dependency in [&to_host, &from_host] {
        // SAFETY: refused before it records anything.
        let set = unsafe { recorder.set_event(&event, dependency) };
        assert!(
            matches!(
                set,
                Err(VulkanError::Command(CommandError::Invalid(
                    "an event a list sets can't order host accesses"
                )))
            ),
            "{set:?}"
        );
    }
    if !skip_under_gpu_assisted(test_name, "refuses waits for the host") {
        // SAFETY: no list waits on the event yet, and the wait below
        // follows the host's set.
        unsafe {
            event.set().unwrap();
            recorder.wait_event(&event, &from_host).unwrap();
        }
    }
    drop(recorder.finish().unwrap());
    drop((pool, event, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_set_events_outside_rendering() {
    let Some(test) = test_device("lists_set_events_outside_rendering") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let event = Event::new(&test.device, "in rendering", true).unwrap();
    let mut pool = CommandPool::new(&timeline, "events").unwrap();
    let mut recorder = pool.begin().unwrap();
    let info = vk::RenderingInfo::default()
        .render_area(area())
        .layer_count(1);
    let dependency =
        EventDependency::memory(&[Access::TransferWrite], &[Access::TransferRead]).unwrap();
    let from_host = EventDependency::memory(&[Access::HostWrite], &[Access::TransferRead]).unwrap();
    // SAFETY: the rendering has no attachments, and the events are refused.
    let (set, reset, waited) = unsafe {
        recorder.begin_rendering(&info).unwrap();
        let set = recorder.set_event(&event, &dependency);
        let reset = recorder.reset_event(&event, vk::PipelineStageFlags2::ALL_TRANSFER);
        let waited = recorder.wait_event(&event, &from_host);
        recorder.end_rendering();
        (set, reset, waited)
    };
    assert!(
        matches!(
            reset,
            Err(VulkanError::Command(CommandError::InsideRendering(
                "event resets"
            )))
        ),
        "{reset:?}"
    );
    assert!(
        matches!(
            waited,
            Err(VulkanError::Command(CommandError::InsideRendering(
                "event waits for the host"
            )))
        ),
        "{waited:?}"
    );
    assert!(
        matches!(
            set,
            Err(VulkanError::Command(CommandError::InsideRendering(
                "event sets"
            )))
        ),
        "{set:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, event, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_list_resets_an_event() {
    let Some(test) = test_device("a_list_resets_an_event") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let event = Event::new(&test.device, "reset by a list", false).unwrap();
    // SAFETY: no list waits on the event.
    unsafe { event.set() }.unwrap();
    assert!(event.is_set().unwrap());
    let mut pool = CommandPool::new(&timeline, "events").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing waits on the event, outside rendering.
    unsafe { recorder.reset_event(&event, vk::PipelineStageFlags2::ALL_TRANSFER) }.unwrap();
    submit_and_wait(&timeline, recorder.finish().unwrap());
    assert!(!event.is_set().unwrap());
    drop((pool, event, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_use_events_of_their_device_in_stages_it_has() {
    let name = "lists_use_events_of_their_device_in_stages_it_has";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let foreign = Event::new(&other.device, "foreign", true).unwrap();
    let own = Event::new(&test.device, "own", true).unwrap();
    let dependency =
        EventDependency::memory(&[Access::TransferWrite], &[Access::TransferRead]).unwrap();
    let mut pool = CommandPool::new(&timeline, "events").unwrap();
    let mut recorder = pool.begin().unwrap();
    let transfer = vk::PipelineStageFlags2::ALL_TRANSFER;
    let assert_refused = |refused: Result<(), VulkanError>, reason: &str| {
        let said = refused.unwrap_err().to_string();
        assert!(said.contains(reason), "{said:?} lacks {reason:?}");
    };
    let elsewhere = "the event is from another device";
    let on_host = "a list can't reset an event after the host's stage";
    let feature = "transformFeedback";
    // SAFETY: each command is refused before it records.
    unsafe {
        assert_refused(recorder.wait_event(&foreign, &dependency), elsewhere);
        assert_refused(recorder.reset_event(&foreign, transfer), elsewhere);
        let host = vk::PipelineStageFlags2::HOST;
        assert_refused(recorder.reset_event(&own, host | transfer), on_host);
        let feedback = vk::PipelineStageFlags2::TRANSFORM_FEEDBACK_EXT;
        assert_refused(recorder.reset_event(&own, feedback), feature);
    }
    drop(recorder.finish().unwrap());
    drop((pool, own, foreign, timeline));
    other.finish();
    test.finish();
}
