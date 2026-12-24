//! Saving a compute pipeline's metadata for NVIDIA's generated commands.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::TRANSFERS;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::pipeline::{compute_fns, Pipeline};

impl CommandRecorder<'_> {
    /// Writes `pipeline`'s metadata into its buffer, outside rendering, as
    /// a transfer: order it before generated commands that use the
    /// pipeline as [`crate::barrier::Access::TransferWrite`].
    ///
    /// # Safety
    ///
    /// No work in flight reads the metadata buffer while this writes it.
    pub unsafe fn update_pipeline_indirect_buffer(
        &mut self,
        pipeline: &Arc<Pipeline>,
    ) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        let fns = compute_fns(self.device_shared())?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("pipeline metadata updates").into());
        }
        pipeline.require_on(self.device_shared())?;
        let Some(metadata) = pipeline.indirect_metadata() else {
            return Err(
                CommandError::Invalid("only pipelines made with metadata update it").into(),
            );
        };
        // SAFETY: the extension is on and the pipeline has a metadata
        // buffer, retained below; the caller vouches for the ordering.
        unsafe {
            fns.cmd_update_pipeline_indirect_buffer(
                self.raw(),
                vk::PipelineBindPoint::COMPUTE,
                pipeline.raw(),
            );
        }
        self.track_buffer(metadata);
        self.retain(pipeline.clone());
        Ok(())
    }
}
