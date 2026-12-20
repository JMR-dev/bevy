//! Releasing finished work across every queue timeline of a device.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use std::sync::{Mutex, PoisonError};

use super::{DeviceShared, Workarounds};
use crate::commands::QueueTimeline;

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
