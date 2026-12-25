//! A host-signaled gate for device tests that need a submission held back.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;

use ash::vk;
use tracing::error;

use super::{CommandList, CommandPool, CommandRecorder, QueueTimeline};
use crate::buffer::Buffer;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::MemoryError;
use crate::test_support::TestDevice;

/// Submits `list` behind a closed gate, returns what `probe` finds while
/// the list is certainly pending, then opens the gate and waits for it.
pub(crate) fn while_pending<R>(
    test: &TestDevice,
    timeline: &Arc<QueueTimeline>,
    list: CommandList,
    probe: impl FnOnce() -> R,
) -> R {
    while_all_pending(test, timeline, vec![list], probe)
}

/// The same for several lists of one submission.
pub(crate) fn while_all_pending<R>(
    test: &TestDevice,
    timeline: &Arc<QueueTimeline>,
    lists: Vec<CommandList>,
    probe: impl FnOnce() -> R,
) -> R {
    let gate = Gate::new(test);
    // SAFETY: the gate is a timeline semaphore the host signals below.
    let submission = unsafe { timeline.submit(lists, &[gate.wait_info()], &[]) }.unwrap();
    let found = probe();
    gate.open();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
    found
}

/// Checks that each of `buffers` refuses to map while a list that
/// `record` records, and that uses them all, is pending, and maps once it
/// has finished.
pub(crate) fn assert_unmappable_while_pending(
    test: &TestDevice,
    timeline: &Arc<QueueTimeline>,
    buffers: &[&Arc<Buffer>],
    record: impl FnOnce(&mut CommandRecorder<'_>),
) {
    let mut pool = CommandPool::new(timeline, "held").unwrap();
    let mut recorder = pool.begin().unwrap();
    record(&mut recorder);
    let list = recorder.finish().unwrap();
    let mapped = while_pending(test, timeline, list, || {
        let map = |buffer: &&Arc<Buffer>| buffer.map().map(drop);
        buffers.iter().map(map).collect::<Vec<_>>()
    });
    for (index, result) in mapped.iter().enumerate() {
        assert!(
            matches!(result, Err(VulkanError::Memory(MemoryError::InUseByGpu))),
            "buffer {index}: {result:?}"
        );
    }
    for buffer in buffers {
        drop(buffer.map().unwrap());
    }
}

/// A gate for submissions to wait at. It opens when it's dropped, so a
/// test that fails before opening it leaves nothing waiting forever.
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
        self.signal().unwrap();
    }

    fn signal(&self) -> Result<(), VulkanError> {
        let info = vk::SemaphoreSignalInfo::default()
            .semaphore(self.semaphore)
            .value(1);
        // SAFETY: the semaphore is a timeline at 0, and 1 is greater.
        unsafe { self.device.raw().signal_semaphore(&info) }.during("vkSignalSemaphore")
    }

    /// Opens the gate if it's still closed, and waits for the work behind
    /// it, which uses the semaphore.
    fn open_if_closed(&self) -> Result<(), VulkanError> {
        // SAFETY: the semaphore is a live timeline semaphore of this device.
        let value = unsafe {
            self.device
                .raw()
                .get_semaphore_counter_value(self.semaphore)
        }
        .during("vkGetSemaphoreCounterValue")?;
        if value > 0 {
            return Ok(());
        }
        self.signal()?;
        self.device.wait_idle()
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        if let Err(error) = self.open_if_closed() {
            error!("opening a dropped gate: {error}");
        }
        // SAFETY: a test that opened the gate waited for the work behind
        // it, and otherwise the device is idle.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
    }
}
