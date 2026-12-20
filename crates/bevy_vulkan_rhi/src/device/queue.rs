//! A device queue behind its own lock.

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use crate::queue_selection::QueueSlot;

/// One `VkQueue`. Vulkan requires calls that use a queue (submit, present,
/// sparse binding, debug labels, waiting for idle) to be externally
/// synchronized, so each goes through [`Queue::lock`].
///
/// When several queues must be locked at once, lock them in ascending
/// [`QueueSlot`] order, as [`super::DeviceShared::wait_idle`] does.
#[derive(Debug)]
pub struct Queue {
    slot: QueueSlot,
    raw: Mutex<vk::Queue>,
    /// Whether a `QueueTimeline` owns submissions to this queue.
    claimed: AtomicBool,
}

impl Queue {
    pub(super) fn new(slot: QueueSlot, raw: vk::Queue) -> Self {
        Self {
            slot,
            raw: Mutex::new(raw),
            claimed: AtomicBool::new(false),
        }
    }

    /// Claims the queue for one timeline; `false` when another has it.
    pub(crate) fn claim(&self) -> bool {
        !self.claimed.swap(true, Ordering::AcqRel)
    }

    /// Gives up a claim made with [`Self::claim`].
    pub(crate) fn release(&self) {
        self.claimed.store(false, Ordering::Release);
    }

    /// The family and index this queue was created at.
    pub fn slot(&self) -> QueueSlot {
        self.slot
    }

    /// Takes the queue's lock; hold it for the duration of one queue call.
    pub fn lock(&self) -> MutexGuard<'_, vk::Queue> {
        // The guarded handle never changes, so a poisoned lock still holds a
        // valid queue.
        self.raw.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
