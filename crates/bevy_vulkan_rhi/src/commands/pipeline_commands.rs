//! Binding pipelines and dispatching compute work.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::COMPUTE;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::pipeline::Pipeline;

impl CommandRecorder<'_> {
    /// Binds `pipeline` at its bind point, in place of any shader objects
    /// bound there, and keeps it alive until the list's submission
    /// completes. Refused while transform feedback or a video coding scope
    /// is active, and for a ray tracing library's pipeline or another
    /// device's.
    pub fn bind_pipeline(&mut self, pipeline: &Arc<Pipeline>) -> Result<(), VulkanError> {
        self.outside_video_coding()?;
        self.require_bind_point(pipeline.bind_point())?;
        pipeline.require_on(self.device_shared())?;
        if self.feedback.is_active() {
            return Err(CommandError::AlreadyActive("transform feedback").into());
        }
        if pipeline
            .flags()
            .contains(vk::PipelineCreateFlags2KHR::LIBRARY)
        {
            return Err(CommandError::Invalid(
                "a library's pipeline is linked into others, not bound",
            )
            .into());
        }
        // SAFETY: the pipeline can bind here, and is alive and retained
        // below; binding has no ordering requirements.
        unsafe {
            self.device()
                .cmd_bind_pipeline(self.raw(), pipeline.bind_point(), pipeline.raw());
        }
        self.shaders.unbind(pipeline.bind_point());
        if pipeline.bind_point() == vk::PipelineBindPoint::GRAPHICS {
            self.dynamic.bind(pipeline.dynamic_states());
            self.dynamic.limit_topology(pipeline.topology());
            self.pipeline_stages = pipeline.stages();
        }
        self.retain(pipeline.clone());
        Ok(())
    }

    /// Dispatches `x` × `y` × `z` workgroups of the bound compute pipeline.
    /// Counts over the device's limits, and dispatching inside rendering,
    /// are refused before recording.
    ///
    /// # Safety
    ///
    /// - A compute pipeline is bound, with the descriptor sets and push
    ///   constants it reads.
    /// - The sets hold what its shader declares: views of the same
    ///   dimension, sample count and type of texel, and buffers no smaller.
    /// - The shader accesses nothing past the end of a buffer, unless the
    ///   device has `robustBufferAccess`, or of an image, unless it has
    ///   `robustImageAccess`, and never indexes past an array of
    ///   descriptors.
    /// - Barriers order its accesses against other work.
    pub unsafe fn dispatch(&mut self, x: u32, y: u32, z: u32) -> Result<(), VulkanError> {
        self.require_queue(COMPUTE)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("dispatches").into());
        }
        let max = self.device_shared().limits().max_compute_work_group_count;
        for (value, max) in [x, y, z].into_iter().zip(max) {
            if value > max {
                return Err(CommandError::OverLimit {
                    what: "maxComputeWorkGroupCount",
                    value,
                    max,
                }
                .into());
            }
        }
        // SAFETY: counts are within limits and outside rendering; the caller
        // vouches for the bound state and synchronization.
        unsafe { self.device().cmd_dispatch(self.raw(), x, y, z) };
        Ok(())
    }
}
