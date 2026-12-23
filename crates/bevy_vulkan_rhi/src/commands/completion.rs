//! The semaphore that says how far a queue timeline has come, shared with
//! whatever must know after the timeline itself is gone.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A queue timeline's semaphore. The timeline waits for its submissions
/// before it lets go, so none signals the semaphore once the last `Arc`
/// drops.
pub(crate) struct Completion {
    semaphore: vk::Semaphore,
    device: Arc<DeviceShared>,
}

impl Completion {
    /// A semaphore at zero, before any submission.
    pub(super) fn new(device: &Arc<DeviceShared>) -> Result<Arc<Self>, VulkanError> {
        let mut kind = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(0);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: the baseline features enable timeline semaphores.
        let semaphore = unsafe { device.raw().create_semaphore(&info, None) }
            .during("vkCreateSemaphore (timeline)")?;
        Ok(Arc::new(Self {
            semaphore,
            device: device.clone(),
        }))
    }

    pub(super) fn semaphore(&self) -> vk::Semaphore {
        self.semaphore
    }

    /// The highest value the GPU has signaled.
    pub(crate) fn reached(&self) -> Result<u64, VulkanError> {
        // SAFETY: the semaphore is a live timeline semaphore of this device.
        let value = unsafe {
            self.device
                .raw()
                .get_semaphore_counter_value(self.semaphore)
        };
        self.device.noted(value, "vkGetSemaphoreCounterValue")
    }

    /// Waits up to `timeout` for `value`; `false` on timeout.
    pub(super) fn wait(&self, value: u64, timeout: Duration) -> Result<bool, VulkanError> {
        let semaphores = [self.semaphore];
        let values = [value];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanos = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: the semaphore is a live timeline semaphore of this device.
        match unsafe { self.device.raw().wait_semaphores(&info, nanos) } {
            Err(vk::Result::TIMEOUT) => Ok(false),
            waited => self.device.noted(waited, "vkWaitSemaphores").map(|()| true),
        }
    }
}

impl core::fmt::Debug for Completion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Completion").field(&self.semaphore).finish()
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        // SAFETY: the timeline waited for its submissions before it let go,
        // so nothing signals or waits on the semaphore.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
    }
}
