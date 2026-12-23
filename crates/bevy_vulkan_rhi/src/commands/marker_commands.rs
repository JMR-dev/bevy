//! Recording breadcrumbs that show how far the GPU got: AMD buffer markers,
//! written to memory as commands finish, and NVIDIA checkpoints, read from
//! the queue after the device is lost.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::TRANSFERS;
use super::recorder::{require_usage, CommandRecorder};
use crate::buffer::Buffer;
use crate::diagnostics::DiagnosticsError;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Writes `marker` to `buffer` at `offset` once every command before it
    /// has finished `stage`. The write is a transfer write.
    ///
    /// # Safety
    /// Barriers order the write against other accesses to those 4 bytes.
    pub unsafe fn write_buffer_marker(
        &mut self,
        stage: vk::PipelineStageFlags,
        (buffer, offset): (&Arc<Buffer>, vk::DeviceSize),
        marker: u32,
    ) -> Result<(), VulkanError> {
        self.outside_video_coding()?;
        self.require_queue(TRANSFERS)?;
        let functions = self
            .device_shared()
            .extension_fns
            .buffer_marker
            .as_ref()
            .ok_or(DiagnosticsError::NeedsExtension("VK_AMD_buffer_marker"))?;
        if stage.as_raw().count_ones() != 1 {
            return Err(DiagnosticsError::Invalid("a marker names exactly one stage").into());
        }
        // The newer flags keep every older stage's bit.
        let stage_bit = u64::from(stage.as_raw());
        self.require_pipeline_stages(vk::PipelineStageFlags2::from_raw(stage_bit))?;
        require_usage(buffer, vk::BufferUsageFlags::TRANSFER_DST, "buffer markers")?;
        let fits = offset
            .checked_add(4)
            .is_some_and(|end| end <= buffer.size());
        if !offset.is_multiple_of(4) || !fits {
            return Err(DiagnosticsError::Invalid(
                "a marker takes 4 aligned bytes inside the buffer",
            )
            .into());
        }
        // SAFETY: the extension is on, the 4 bytes are in a buffer that takes
        // transfer writes, and the caller orders the write.
        unsafe {
            functions.cmd_write_buffer_marker(self.raw(), stage, buffer.raw(), offset, marker);
        }
        self.track_buffer(buffer);
        Ok(())
    }

    /// Records checkpoint `marker`. After a device loss, the queue reports
    /// the last checkpoints each stage reached.
    pub fn set_checkpoint(&mut self, marker: usize) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        let functions = self
            .device_shared()
            .extension_fns
            .checkpoints
            .as_ref()
            .ok_or(DiagnosticsError::NeedsExtension(
                "VK_NV_device_diagnostic_checkpoints",
            ))?;
        // The driver stores the marker as an opaque pointer-sized value and
        // never dereferences it.
        let tag = core::ptr::without_provenance::<core::ffi::c_void>(marker);
        // SAFETY: the extension is on and the list is recording.
        unsafe { functions.cmd_set_checkpoint(self.raw(), tag) };
        Ok(())
    }
}
