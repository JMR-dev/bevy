//! Ray tracing pipelines, and the group handles and stack sizes drivers
//! report for them.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::ray_tracing_create::create_ray_tracing;
use super::{Pipeline, PipelineCache, PipelineError, RayTracingLibrary, ShaderStage};
use crate::capabilities::capability::Feature;
use crate::deferred::DeferredOperation;
use crate::descriptor::PipelineLayout;
use crate::error::{VkResultExt, VulkanError};
use crate::ray_tracing::{
    functions, ray_tracing_limits, LibraryInterface, RayTracingError, ShaderGroup,
};

/// What a ray tracing pipeline is made from.
#[derive(Clone, Copy, Debug)]
pub struct RayTracingPipelineDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The layout, which its libraries share.
    pub layout: &'a Arc<PipelineLayout>,
    /// The stages, which groups name by index.
    pub stages: &'a [ShaderStage<'a>],
    /// The groups, which shader binding tables name by index; each
    /// library's follow, in order.
    pub groups: &'a [ShaderGroup],
    /// How deep rays may recurse; 1 lets only ray generation trace.
    pub max_recursion_depth: u32,
    /// Whether the stack size is set while recording.
    pub dynamic_stack_size: bool,
    /// A cache to look in and add to.
    pub cache: Option<&'a PipelineCache>,
    /// Create flags.
    pub flags: vk::PipelineCreateFlags2KHR,
    /// A deferred operation to compile on, if any.
    pub deferred: Option<Deferral<'a>>,
    /// Libraries to link, made with this recursion depth and interface.
    pub libraries: &'a [Arc<RayTracingLibrary>],
    /// What the shaders pass between them; a pipeline linking libraries
    /// needs it. Needs `VK_KHR_pipeline_library`.
    pub interface: Option<LibraryInterface>,
    /// Handles captured from a pipeline made with the same description,
    /// one for each of `groups`, to give its groups again. Needs the
    /// capture replay flag, and [`Pipeline::ray_tracing`] says when a
    /// device can replay them.
    pub replay_handles: Option<&'a [u8]>,
}

/// A deferred operation a pipeline compiles on, joined on up to `threads`
/// threads, the calling one included, before creation returns.
#[derive(Clone, Copy, Debug)]
pub struct Deferral<'a> {
    /// The operation; creation fails while another command uses it.
    pub operation: &'a DeferredOperation,
    /// The most threads to join on.
    pub threads: usize,
}

impl Pipeline {
    /// A ray tracing pipeline, which can trace; make libraries with
    /// [`RayTracingLibrary::new`].
    ///
    /// # Safety
    ///
    /// As for [`Self::compute`], for each stage. Shaders that call each
    /// other, those of the libraries included, must agree on the payloads,
    /// hit attributes and callable data they pass, and an interface, if
    /// given, must have room for them.
    ///
    /// Without `rayTracingPipelineShaderGroupHandleCaptureReplayMixed`, a
    /// device that has made ray tracing pipelines or libraries takes
    /// [`RayTracingPipelineDesc::replay_handles`] only if an earlier one had
    /// them, so make one that replays before any that don't. No other
    /// thread may make one without them at the same time either.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{Pipeline, RayTracingPipelineDesc};
    /// # fn make(desc: &RayTracingPipelineDesc<'_>) {
    /// Pipeline::ray_tracing(desc);
    /// # }
    /// ```
    pub unsafe fn ray_tracing(desc: &RayTracingPipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: the caller vouches for the stages.
        unsafe { create_ray_tracing(desc, false) }
    }

    /// The handles of `count` groups from `first`, in group order, for a
    /// shader binding table.
    pub fn group_handles(&self, first: u32, count: u32) -> Result<Vec<u8>, VulkanError> {
        self.check_groups(first, count)?;
        self.check_handles_allowed()?;
        let fns = functions(self.device())?;
        let handle_size = ray_tracing_limits(self.device())?.sbt.handle_size as usize;
        let size = handle_size * count as usize;
        // SAFETY: the groups are the pipeline's own, and the data is sized
        // for their handles.
        unsafe { fns.get_ray_tracing_shader_group_handles(self.raw(), first, count, size) }
            .during("vkGetRayTracingShaderGroupHandlesKHR")
    }

    /// The handles of `count` groups from `first` to replay them in a
    /// later pipeline; it must have been made with the capture replay
    /// flag.
    pub fn capture_replay_handles(&self, first: u32, count: u32) -> Result<Vec<u8>, VulkanError> {
        self.check_groups(first, count)?;
        self.check_handles_allowed()?;
        let capture = vk::PipelineCreateFlags2KHR::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY;
        if !self.flags().contains(capture) {
            return Err(RayTracingError::Invalid("the pipeline wasn't made for capture").into());
        }
        let fns = functions(self.device())?;
        let handle_size = ray_tracing_limits(self.device())?.replay_handle_size as usize;
        let size = handle_size * count as usize;
        // SAFETY: the groups are the pipeline's own, it was made for
        // capture, and the data is sized for the replay handles.
        unsafe {
            fns.get_ray_tracing_capture_replay_shader_group_handles(self.raw(), first, count, size)
        }
        .during("vkGetRayTracingCaptureReplayShaderGroupHandlesKHR")
    }

    /// The stack bytes `shader` of `group` needs, for working out a
    /// dynamic stack size. The group must have that shader.
    pub fn group_stack_size(
        &self,
        group: u32,
        shader: vk::ShaderGroupShaderKHR,
    ) -> Result<u64, VulkanError> {
        self.check_groups(group, 1)?;
        if !self.ray_tracing_groups()[group as usize].group.has(shader) {
            return Err(RayTracingError::Invalid("the group has no such shader").into());
        }
        let fns = functions(self.device())?;
        // SAFETY: the group is the pipeline's own and has the shader.
        Ok(unsafe { fns.get_ray_tracing_shader_group_stack_size(self.raw(), group, shader) })
    }

    /// Refuses a library's handles unless the device gives them out.
    fn check_handles_allowed(&self) -> Result<(), PipelineError> {
        let feature = Feature::PIPELINE_LIBRARY_GROUP_HANDLES;
        let is_library = self.flags().contains(vk::PipelineCreateFlags2KHR::LIBRARY);
        if is_library && !self.device().has(feature) {
            return Err(PipelineError::FeatureNotEnabled(feature.name()));
        }
        Ok(())
    }

    fn check_groups(&self, first: u32, count: u32) -> Result<(), RayTracingError> {
        if self.bind_point() != vk::PipelineBindPoint::RAY_TRACING_KHR {
            return Err(RayTracingError::Invalid(
                "only ray tracing pipelines have groups",
            ));
        }
        match first.checked_add(count) {
            Some(end) if count > 0 && end <= self.group_count() => Ok(()),
            _ => Err(RayTracingError::Invalid(
                "the groups run past the pipeline's",
            )),
        }
    }
}
