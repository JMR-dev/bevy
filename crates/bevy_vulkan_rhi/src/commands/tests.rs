//! Device tests for recording, submission and retention.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::gate::Gate;
use super::{CommandError, CommandPool, QueueTimeline};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

const WAIT: Duration = Duration::from_secs(10);

struct Fixture {
    allocator: Arc<MemoryAllocator>,
    timeline: Arc<QueueTimeline>,
}

fn fixture(test: &TestDevice) -> Fixture {
    let config = AllocatorConfig {
        device_block_size: 4 << 20,
        host_block_size: 4 << 20,
        transient_block_size: 4 << 20,
        dedicated_threshold: 1 << 20,
    };
    Fixture {
        allocator: MemoryAllocator::new(&test.device, config).expect("allocator"),
        timeline: QueueTimeline::new(&test.device, QueueRole::Graphics).expect("timeline"),
    }
}

fn buffer(fixture: &Fixture, name: &str, size: u64, memory: MemoryUsage) -> Arc<Buffer> {
    let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&fixture.allocator, &desc).expect("buffer")
}

/// A timeline semaphore the host signals, to hold a submission back.

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn copies_fills_and_updates_buffers() {
    let Some(test) = test_device("copies_fills_and_updates_buffers") else {
        return;
    };
    let fixture = fixture(&test);
    let upload = buffer(&fixture, "upload", 64, MemoryUsage::Upload);
    let local = buffer(&fixture, "local", 64, MemoryUsage::DeviceLocal);
    let readback = buffer(&fixture, "readback", 64, MemoryUsage::Readback);
    upload.map().unwrap().write(0, &[7; 64]).unwrap();

    let mut pool = CommandPool::new(&fixture.timeline, "copies").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: each transfer is separated from the next use by a barrier below.
    unsafe {
        recorder
            .memory_barrier(&[Access::HostWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .copy_buffer(&upload, &local, &[vk::BufferCopy::default().size(64)])
            .unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferWrite])
            .unwrap();
        recorder.fill_buffer(&local, 16, 16, 0x0101_0101).unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferWrite])
            .unwrap();
        recorder.update_buffer(&local, 32, &[2; 8]).unwrap();
        recorder
            .buffer_barrier(&local, &[Access::TransferWrite], &[Access::TransferRead])
            .unwrap();
        recorder
            .copy_buffer(&local, &readback, &[vk::BufferCopy::default().size(64)])
            .unwrap();
        recorder
            .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores, and the list's commands are synchronized above.
    let submission = unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());

    let mut out = [0_u8; 64];
    readback.map().unwrap().read(0, &mut out).unwrap();
    let mut expected = [7_u8; 64];
    expected[16..32].fill(1);
    expected[32..40].fill(2);
    assert_eq!(out, expected);
    drop((upload, local, readback, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn retains_resources_until_maintained_and_guards_host_access() {
    let Some(test) = test_device("retains_resources_until_maintained_and_guards_host_access")
    else {
        return;
    };
    let fixture = fixture(&test);
    let gate = Gate::new(&test);
    let readback = buffer(&fixture, "gated", 16, MemoryUsage::Readback);
    let weak = Arc::downgrade(&readback);
    let mut pool = CommandPool::new(&fixture.timeline, "gated").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the fill finishes before the host reads, by the wait below.
    unsafe { recorder.fill_buffer(&readback, 0, 16, 5).unwrap() };
    recorder
        .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: the gate is a timeline semaphore the host signals below.
    let submission = unsafe {
        fixture
            .timeline
            .submit(vec![list], &[gate.wait_info()], &[])
    }
    .unwrap();

    assert!(matches!(
        readback.map(),
        Err(VulkanError::Memory(MemoryError::InUseByGpu))
    ));
    assert!(matches!(
        pool.reset(),
        Err(VulkanError::Command(CommandError::PoolBusy))
    ));
    drop(readback);
    assert!(
        weak.upgrade().is_some(),
        "the submission keeps the buffer alive"
    );
    assert_eq!(fixture.timeline.maintain(usize::MAX), 0);

    gate.open();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
    assert_eq!(fixture.timeline.maintain(usize::MAX), 1);
    assert!(weak.upgrade().is_none(), "maintain released the buffer");
    assert!(pool.reset().is_ok());
    drop((pool, gate, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sync_validation_reports_a_missing_barrier() {
    const TEST: &str = "sync_validation_reports_a_missing_barrier";
    let Some(mut test) = test_device(TEST) else {
        return;
    };
    if !test.validation_enabled() {
        crate::test_support::skip(TEST, &"the validation layer is off");
        return test.finish();
    }
    let fixture = fixture(&test);
    let target = buffer(&fixture, "raced", 16, MemoryUsage::DeviceLocal);
    let mut pool = CommandPool::new(&fixture.timeline, "race").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: deliberately unsynchronized; the GPU writes the same bytes twice
    // in either order, which is harmless but a hazard by the spec.
    unsafe {
        recorder.fill_buffer(&target, 0, 16, 1).unwrap();
        recorder.fill_buffer(&target, 0, 16, 2).unwrap();
    }
    test.expect_validation_error("SYNC-HAZARD-WRITE-AFTER-WRITE");
    drop(recorder.finish().unwrap());
    drop((target, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn maintain_releases_at_most_its_budget() {
    let Some(test) = test_device("maintain_releases_at_most_its_budget") else {
        return;
    };
    let fixture = fixture(&test);
    let mut pool = CommandPool::new(&fixture.timeline, "budget").unwrap();
    let mut last = None;
    for _ in 0..3 {
        let list = pool.begin().unwrap().finish().unwrap();
        // SAFETY: empty command buffers, no semaphores.
        last = Some(unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap());
    }
    assert!(fixture.timeline.wait(last.unwrap(), WAIT).unwrap());
    assert_eq!(fixture.timeline.maintain(1), 1);
    assert_eq!(test.device.maintain(usize::MAX), 2);
    assert!(pool.reset().is_ok());
    drop((pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn checks_recording_arguments() {
    let Some(test) = test_device("checks_recording_arguments") else {
        return;
    };
    let fixture = fixture(&test);
    assert!(matches!(
        QueueTimeline::new(&test.device, QueueRole::Graphics),
        Err(VulkanError::Command(CommandError::TimelineTaken))
    ));
    let small = buffer(&fixture, "small", 16, MemoryUsage::DeviceLocal);
    let mut pool = CommandPool::new(&fixture.timeline, "checks").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: every call below is rejected before it records anything.
    unsafe {
        let copy = [vk::BufferCopy::default().src_offset(8).size(16)];
        assert!(matches!(
            recorder.copy_buffer(&small, &small, &copy),
            Err(VulkanError::Command(CommandError::OutOfRange { .. }))
        ));
        assert!(matches!(
            recorder.fill_buffer(&small, 2, 4, 0),
            Err(VulkanError::Command(CommandError::Misaligned(_)))
        ));
        assert!(matches!(
            recorder.update_buffer(&small, 0, &[0; 3]),
            Err(VulkanError::Command(CommandError::Misaligned(_)))
        ));
    }
    drop(recorder.finish().unwrap());
    drop((small, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn trimming_a_pool_keeps_its_lists_and_lets_it_record() {
    let Some(test) = test_device("trimming_a_pool_keeps_its_lists_and_lets_it_record") else {
        return;
    };
    let fixture = fixture(&test);
    let local = buffer(&fixture, "local", 64, MemoryUsage::DeviceLocal);
    let mut pool = CommandPool::new(&fixture.timeline, "trimmed").unwrap();
    for _ in 0..2 {
        let mut recorder = pool.begin().unwrap();
        // SAFETY: nothing else uses the buffer while the list runs.
        unsafe { recorder.fill_buffer(&local, 0, 64, 1) }.unwrap();
        let list = recorder.finish().unwrap();
        pool.trim();
        // SAFETY: no semaphores, and the list has one command.
        let submission = unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap();
        assert!(fixture.timeline.wait(submission, WAIT).unwrap());
        pool.reset().unwrap();
        pool.trim();
    }
    drop((pool, local, fixture));
    test.finish();
}

/// Drivers reuse the dropped timeline's semaphore handle for the new one,
/// which the validation layer hides by wrapping handles.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_new_timeline_refuses_what_a_dropped_one_made() {
    let Some(test) = test_device("a_new_timeline_refuses_what_a_dropped_one_made") else {
        return;
    };
    let first = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&first, "first").unwrap();
    let submitted = pool.begin().unwrap().finish().unwrap();
    let kept = pool.begin().unwrap().finish().unwrap();
    // SAFETY: an empty command buffer, no semaphores.
    let submission = unsafe { first.submit(vec![submitted], &[], &[]) }.unwrap();
    drop((pool, first));

    let second = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    assert!(matches!(
        second.is_complete(submission),
        Err(VulkanError::Command(CommandError::WrongTimeline))
    ));
    // SAFETY: an empty command buffer, no semaphores.
    let resubmitted = unsafe { second.submit(vec![kept], &[], &[]) };
    assert!(matches!(
        resubmitted,
        Err(VulkanError::Command(CommandError::WrongTimeline))
    ));
    drop(second);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn submitting_leaves_out_structs_chained_to_semaphores() {
    let name = "submitting_leaves_out_structs_chained_to_semaphores";
    let Some(test) = test_device(name) else {
        return;
    };
    let fixture = fixture(&test);
    let (waited, signaled) = (Gate::new(&test), Gate::new(&test));
    waited.open();
    let stray = vk::MemoryBarrier2::default();
    let chained = |gate: &Gate| vk::SemaphoreSubmitInfo {
        p_next: (&raw const stray).cast(),
        ..gate.wait_info()
    };
    let (waits, signals) = ([chained(&waited)], [chained(&signaled)]);
    // SAFETY: the first semaphore is signaled, the second isn't, and both
    // outlive the wait below.
    let submission = unsafe { fixture.timeline.submit(Vec::new(), &waits, &signals) }.unwrap();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
    fixture.timeline.maintain(usize::MAX);
    drop((waited, signaled, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_timelines_own_semaphore_is_refused_as_a_signal() {
    let Some(test) = test_device("a_timelines_own_semaphore_is_refused_as_a_signal") else {
        return;
    };
    let fixture = fixture(&test);
    let own = vk::SemaphoreSubmitInfo::default()
        .semaphore(fixture.timeline.semaphore())
        .value(1)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
    // SAFETY: refused before anything is submitted.
    let refused = unsafe { fixture.timeline.submit(Vec::new(), &[], &[own]) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::Command(CommandError::Invalid(
                "only a timeline itself signals its semaphore"
            )))
        ),
        "{refused:?}"
    );
    drop(fixture);
    test.finish();
}
