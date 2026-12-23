//! Debug labels on command lists and queues, for capture tools and validation
//! messages. Labels are counted even when debug utils are off, so unbalanced
//! labels fail the same way with or without them.

use core::sync::atomic::{AtomicU32, Ordering};

use ash::vk;

use super::queue_rules::LABELS;
use super::recorder::CommandRecorder;
use super::timeline::QueueTimeline;
use super::CommandError;
use crate::debug_names::with_c_name;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// How many labels are open; ends must match begins.
#[derive(Debug, Default)]
pub(super) struct LabelDepth(AtomicU32);

impl LabelDepth {
    fn open(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn close(&self) -> Result<(), CommandError> {
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |depth| {
                depth.checked_sub(1)
            })
            .map(|_| ())
            .map_err(|_| CommandError::NoOpenLabel)
    }

    /// Labels still open.
    pub(super) fn count(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Calls `call` with debug utils and a label, when the instance has them.
fn with_label(
    device: &DeviceShared,
    name: &str,
    color: [f32; 4],
    call: impl FnOnce(&ash::ext::debug_utils::Device, &vk::DebugUtilsLabelEXT<'_>),
) {
    let Some(debug_utils) = &device.extension_fns.debug_utils else {
        return;
    };
    with_c_name(name, |c_name| {
        let label = vk::DebugUtilsLabelEXT::default()
            .label_name(c_name)
            .color(color);
        call(debug_utils, &label);
    });
}

impl CommandRecorder<'_> {
    /// Opens a labeled region of the list; close it with [`Self::end_label`].
    pub fn begin_label(&mut self, name: &str, color: [f32; 4]) {
        let raw = self.raw();
        self.with_label(name, color, |fns, label| {
            // SAFETY: the buffer is recording, and the label outlives the call.
            unsafe { fns.cmd_begin_debug_utils_label(raw, label) };
        });
        self.labels.open();
    }

    /// Closes the innermost label this list opened.
    pub fn end_label(&mut self) -> Result<(), VulkanError> {
        self.labels.close()?;
        if self.records_on(LABELS)
            && let Some(fns) = &self.device_shared().extension_fns.debug_utils
        {
            // SAFETY: the buffer is recording and has an open label.
            unsafe { fns.cmd_end_debug_utils_label(self.raw()) };
        }
        Ok(())
    }

    /// Marks a single point in the list.
    pub fn insert_label(&mut self, name: &str, color: [f32; 4]) {
        let raw = self.raw();
        self.with_label(name, color, |fns, label| {
            // SAFETY: the buffer is recording, and the label outlives the call.
            unsafe { fns.cmd_insert_debug_utils_label(raw, label) };
        });
    }

    /// As [`with_label`], on the few queue families that take no labels
    /// doing nothing.
    fn with_label(
        &self,
        name: &str,
        color: [f32; 4],
        call: impl FnOnce(&ash::ext::debug_utils::Device, &vk::DebugUtilsLabelEXT<'_>),
    ) {
        if self.records_on(LABELS) {
            with_label(self.device_shared(), name, color, call);
        }
    }
}

impl QueueTimeline {
    /// Opens a labeled region of the queue's work.
    pub fn begin_label(&self, name: &str, color: [f32; 4]) {
        with_label(self.device(), name, color, |fns, label| {
            let queue = self.queue().lock();
            // SAFETY: the queue is locked, and the label outlives the call.
            unsafe { fns.queue_begin_debug_utils_label(*queue, label) };
        });
        self.labels.open();
    }

    /// Closes the innermost label opened on this queue.
    pub fn end_label(&self) -> Result<(), VulkanError> {
        self.labels.close()?;
        if let Some(fns) = &self.device().extension_fns.debug_utils {
            let queue = self.queue().lock();
            // SAFETY: the queue is locked and has an open label.
            unsafe { fns.queue_end_debug_utils_label(*queue) };
        }
        Ok(())
    }

    /// Marks a single point in the queue's work.
    pub fn insert_label(&self, name: &str, color: [f32; 4]) {
        with_label(self.device(), name, color, |fns, label| {
            let queue = self.queue().lock();
            // SAFETY: the queue is locked, and the label outlives the call.
            unsafe { fns.queue_insert_debug_utils_label(*queue, label) };
        });
    }
}
