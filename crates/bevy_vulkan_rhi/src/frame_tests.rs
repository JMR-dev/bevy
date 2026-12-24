//! Device tests for frames in flight. Every wait is bounded.

use alloc::vec::Vec;

use ash::vk;

use crate::buffer::Buffer;
use crate::commands::gate::Gate;
use crate::device::DeviceShared;
use crate::frame::{FrameSync, FrameTicket, FRAMES_IN_FLIGHT};
use crate::memory::MemoryUsage;
use crate::test_fixture::{read, Fixture};
use crate::test_support::test_device;

/// More frames than there are slots, so that every slot is used again.
const FRAMES: u32 = 2 * FRAMES_IN_FLIGHT as u32 + 1;

const WAIT_NS: u64 = 10_000_000_000;

/// Starts the next frame, which must be free to start.
fn begin(frames: &mut FrameSync) -> FrameTicket {
    // SAFETY: `submit` marks each frame it submits, and signals the timeline
    // with the ticket's value.
    unsafe { frames.begin() }
        .unwrap()
        .expect("the slot's last frame finishes in time")
}

/// Records a write of the frame's number to its own word of `target`.
fn record(device: &DeviceShared, frames: &FrameSync, ticket: &FrameTicket, target: &Buffer) {
    let commands = frames.slot(ticket).command_buffer;
    let number = u32::try_from(ticket.signal_value()).unwrap();
    let offset = u64::from(number - 1) * 4;
    let begin =
        vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    let to_host = [vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::HOST)
        .dst_access_mask(vk::AccessFlags2::HOST_READ)];
    let barrier = vk::DependencyInfo::default().memory_barriers(&to_host);
    let raw = device.raw();
    // SAFETY: `begin` reset the slot's commands, and the word is within the
    // buffer, which outlives the frames.
    unsafe {
        raw.begin_command_buffer(commands, &begin).unwrap();
        raw.cmd_fill_buffer(commands, target.raw(), offset, 4, number);
        raw.cmd_pipeline_barrier2(commands, &barrier);
        raw.end_command_buffer(commands).unwrap();
    }
}

/// Submits the frame's commands to run after `waits`, and marks it.
fn submit(
    device: &DeviceShared,
    frames: &mut FrameSync,
    ticket: &FrameTicket,
    waits: &[vk::SemaphoreSubmitInfo<'_>],
) {
    let commands = [
        vk::CommandBufferSubmitInfo::default().command_buffer(frames.slot(ticket).command_buffer)
    ];
    let signals = [vk::SemaphoreSubmitInfo::default()
        .semaphore(frames.timeline())
        .value(ticket.signal_value())
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
    let info = vk::SubmitInfo2::default()
        .wait_semaphore_infos(waits)
        .command_buffer_infos(&commands)
        .signal_semaphore_infos(&signals);
    let queue = device.graphics_queue().lock();
    // SAFETY: the commands are recorded, the timeline's value increases, and
    // the queue's lock is held.
    unsafe {
        device
            .raw()
            .queue_submit2(*queue, &[info], vk::Fence::null())
    }
    .unwrap();
    drop(queue);
    frames.mark_submitted(ticket);
}

/// Signals `image_available` as acquiring an image would, and waits for it.
fn signal_as_an_acquire(device: &DeviceShared, image_available: vk::Semaphore) {
    let signals = [vk::SemaphoreSubmitInfo::default()
        .semaphore(image_available)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
    let info = vk::SubmitInfo2::default().signal_semaphore_infos(&signals);
    let raw = device.raw();
    // SAFETY: the semaphore is unsignaled with nothing pending, the queue's
    // lock is held for the submission, and the fence is waited on before it
    // is destroyed.
    unsafe {
        let fence = raw
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .unwrap();
        let queue = device.graphics_queue().lock();
        raw.queue_submit2(*queue, &[info], fence).unwrap();
        drop(queue);
        raw.wait_for_fences(&[fence], true, WAIT_NS).unwrap();
        raw.destroy_fence(fence, None);
    }
}

/// Waits for the frame that signals `value`.
fn wait_for(device: &DeviceShared, frames: &FrameSync, value: u64) {
    let (semaphores, values) = ([frames.timeline()], [value]);
    let info = vk::SemaphoreWaitInfo::default()
        .semaphores(&semaphores)
        .values(&values);
    // SAFETY: the frames own the semaphore, and they're alive.
    unsafe { device.raw().wait_semaphores(&info, WAIT_NS) }.unwrap();
}

/// Checks that frames 1 to `count` each wrote their number.
fn assert_written(target: &Buffer, count: u32) {
    let expected: Vec<u8> = (1..=count).flat_map(u32::to_ne_bytes).collect();
    assert_eq!(read(target), expected);
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn runs_more_frames_than_there_are_slots() {
    let Some(test) = test_device("runs_more_frames_than_there_are_slots") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let empty = [0; FRAMES as usize * 4];
    let target = fixture.buffer(
        &empty,
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let mut frames = FrameSync::new(&test.device).unwrap();
    let mut used = Vec::new();
    for number in 1..=u64::from(FRAMES) {
        let ticket = begin(&mut frames);
        assert_eq!(ticket.signal_value(), number);
        used.push(frames.slot(&ticket).command_buffer);
        record(&test.device, &frames, &ticket, &target);
        submit(&test.device, &mut frames, &ticket, &[]);
    }
    wait_for(&test.device, &frames, u64::from(FRAMES));
    assert_written(&target, FRAMES);
    assert_ne!(used[0], used[1]);
    assert_eq!(used[0], used[FRAMES_IN_FLIGHT], "the slots take turns");
    drop(frames);
    drop((target, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn waits_for_a_slots_last_frame_before_reusing_it() {
    let Some(test) = test_device("waits_for_a_slots_last_frame_before_reusing_it") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let empty = [0; (FRAMES_IN_FLIGHT + 1) * 4];
    let target = fixture.buffer(
        &empty,
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let mut frames = FrameSync::new(&test.device).unwrap();
    let gate = Gate::new(&test);
    for _ in 0..FRAMES_IN_FLIGHT {
        let ticket = begin(&mut frames);
        record(&test.device, &frames, &ticket, &target);
        submit(&test.device, &mut frames, &ticket, &[gate.wait_info()]);
    }
    // SAFETY: as in `begin`.
    let while_held = unsafe { frames.begin() }.map(|ticket| ticket.is_some());
    gate.open();
    wait_for(&test.device, &frames, FRAMES_IN_FLIGHT as u64);
    assert!(!while_held.unwrap(), "every slot is in use");

    let ticket = begin(&mut frames);
    record(&test.device, &frames, &ticket, &target);
    submit(&test.device, &mut frames, &ticket, &[]);
    wait_for(&test.device, &frames, ticket.signal_value());
    assert_written(&target, FRAMES_IN_FLIGHT as u32 + 1);
    drop(frames);
    drop((gate, target, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_frame_given_up_before_its_submission_is_handed_out_again() {
    let test_name = "a_frame_given_up_before_its_submission_is_handed_out_again";
    let Some(test) = test_device(test_name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let empty = [0; FRAMES as usize * 4];
    let target = fixture.buffer(
        &empty,
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let mut frames = FrameSync::new(&test.device).unwrap();
    for number in 1..=u64::from(FRAMES) {
        let given_up = begin(&mut frames);
        let signaled = frames.slot(&given_up).image_available;
        signal_as_an_acquire(&test.device, signaled);
        record(&test.device, &frames, &given_up, &target);

        let ticket = begin(&mut frames);
        assert_eq!(ticket.signal_value(), number);
        // Signaling the old semaphore again would be a validation error.
        let image_available = frames.slot(&ticket).image_available;
        signal_as_an_acquire(&test.device, image_available);
        record(&test.device, &frames, &ticket, &target);
        let acquired = vk::SemaphoreSubmitInfo::default()
            .semaphore(image_available)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
        submit(&test.device, &mut frames, &ticket, &[acquired]);
    }
    wait_for(&test.device, &frames, u64::from(FRAMES));
    assert_written(&target, FRAMES);
    drop(frames);
    drop((target, fixture));
    test.finish();
}
