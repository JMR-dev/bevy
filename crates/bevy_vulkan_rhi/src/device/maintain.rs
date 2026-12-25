//! Releasing finished work across every queue timeline of a device.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::time::Duration;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use tracing::error;

use super::{DeviceShared, Workarounds};
use crate::commands::QueueTimeline;
use crate::error::VulkanError;

/// How long [`DeviceShared::release_finished`] waits for other threads. It
/// needs a limit: the caller may itself be part of a release, or hold a lock
/// that one needs.
const RELEASE_WAIT: Duration = Duration::from_millis(500);

/// Weak references to a device's queue timelines. Weak, because each
/// timeline holds the device.
#[derive(Debug, Default)]
pub(super) struct TimelineRegistry {
    timelines: Mutex<Vec<Weak<QueueTimeline>>>,
}

impl TimelineRegistry {
    fn live(&self) -> Vec<Arc<QueueTimeline>> {
        // The list only gains and loses whole entries, so a poisoned lock
        // still holds a usable list.
        let mut timelines = self
            .timelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        timelines.retain(|timeline| timeline.strong_count() > 0);
        timelines.iter().filter_map(Weak::upgrade).collect()
    }
}

impl core::fmt::Debug for DeviceShared {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeviceShared")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl DeviceShared {
    /// Releases the resources of finished submissions on every queue
    /// timeline, at most `budget` submissions in all. Returns how many were
    /// released.
    pub fn maintain(&self, budget: usize) -> usize {
        // Upgrade first and release the registry lock, so dropping resources
        // never happens under it.
        let mut released = 0;
        for timeline in self.timelines.live() {
            released += timeline.maintain(budget - released);
        }
        released
    }

    /// Releases the resources of every finished submission, and waits a
    /// moment for those that other threads are already releasing.
    pub(crate) fn release_finished(&self) {
        let deadline = Instant::now() + RELEASE_WAIT;
        for timeline in self.timelines.live() {
            timeline.maintain(usize::MAX);
            let remaining = deadline.saturating_duration_since(Instant::now());
            timeline.wait_for_releases(remaining);
        }
    }

    /// Waits until the GPU is idle, and returns whether `what` may be destroyed.
    /// If waiting fails, as it can when memory runs out, the GPU may still use it.
    /// Then this logs that `what` leaks, which the caller must do, along with an
    /// `Arc` of the device. On a lost device nothing runs, so all may go.
    pub fn is_done_with(&self, what: &str) -> bool {
        self.is_work_over(&self.wait_idle(), what)
    }

    /// As [`Self::is_done_with`], for work that was already `waited` for.
    pub(crate) fn is_work_over(&self, waited: &Result<(), VulkanError>, what: &str) -> bool {
        let over = is_over(waited, self.is_loss_confirmed());
        match waited {
            Err(error) if over => error!("before destroying {what}: {error}"),
            Err(error) => error!("the GPU may still use {what} ({error}); leaking it"),
            Ok(()) => {}
        }
        over
    }

    /// Driver bugs this device works around.
    pub fn workarounds(&self) -> Workarounds {
        self.workarounds
    }

    pub(crate) fn register_timeline(&self, timeline: &Arc<QueueTimeline>) {
        let mut timelines = self
            .timelines
            .timelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        timelines.push(Arc::downgrade(timeline));
    }
}

/// Whether the work that was `waited` for no longer uses anything, so that
/// what it used may be destroyed. Nothing runs on a lost device.
fn is_over<E>(waited: &Result<(), E>, device_lost: bool) -> bool {
    waited.is_ok() || device_lost
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::is_over;

    #[test]
    fn objects_go_once_their_work_is_over_or_the_device_lost() {
        let done = Ok::<(), vk::Result>(());
        assert!(is_over(&done, false));
        assert!(is_over(&done, true));
        for error in [
            vk::Result::TIMEOUT,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            assert!(!is_over(&Err(error), false), "{error:?}");
            assert!(is_over(&Err(error), true), "{error:?}");
        }
    }
}
