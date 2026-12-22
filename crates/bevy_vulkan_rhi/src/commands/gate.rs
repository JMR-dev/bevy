//! A host-signaled gate for device tests that need a submission held back.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{CommandList, QueueTimeline};
use crate::device::DeviceShared;
use crate::test_support::TestDevice;

/// Submits `list` behind a closed gate, returns what `probe` finds while
/// the list is certainly pending, then opens the gate and waits for it.
/// `probe` returns its findings to check afterward: a panic in it would
/// leave the submission waiting.
pub(crate) fn while_pending<R>(
    test: &TestDevice,
    timeline: &Arc<QueueTimeline>,
    list: CommandList,
    probe: impl FnOnce() -> R,
) -> R {
    let gate = Gate::new(test);
    // SAFETY: the gate is a timeline semaphore the host signals below.
    let submission = unsafe { timeline.submit(vec![list], &[gate.wait_info()], &[]) }.unwrap();
    let found = probe();
    gate.open();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    found
}

pub(crate) struct Gate {
    device: Arc<DeviceShared>,
    semaphore: vk::Semaphore,
}

impl Gate {
    pub(crate) fn new(test: &TestDevice) -> Self {
        let mut kind =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: plain object creation on a live device.
        let semaphore = unsafe { test.device.raw().create_semaphore(&info, None) }.unwrap();
        Self {
            device: test.device.clone(),
            semaphore,
        }
    }

    pub(crate) fn wait_info(&self) -> vk::SemaphoreSubmitInfo<'static> {
        vk::SemaphoreSubmitInfo::default()
            .semaphore(self.semaphore)
            .value(1)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
    }

    pub(crate) fn open(&self) {
        let info = vk::SemaphoreSignalInfo::default()
            .semaphore(self.semaphore)
            .value(1);
        // SAFETY: the semaphore is a timeline at 0, and 1 is greater.
        unsafe { self.device.raw().signal_semaphore(&info) }.unwrap();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // SAFETY: tests open the gate and wait for the work behind it first.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
    }
}
