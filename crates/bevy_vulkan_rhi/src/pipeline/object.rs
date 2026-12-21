//! The pipeline object, and turning a creation call's result into one.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::stage::split_flags;
use super::PipelineError;
use crate::descriptor::PipelineLayout;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A compute or graphics pipeline.
#[derive(Debug)]
pub struct Pipeline {
    raw: vk::Pipeline,
    bind_point: vk::PipelineBindPoint,
    /// The states set while recording rather than at creation; empty for
    /// compute pipelines.
    dynamic_states: Vec<vk::DynamicState>,
    layout: Arc<PipelineLayout>,
    device: Arc<DeviceShared>,
}

impl Pipeline {
    /// The raw handle.
    pub fn raw(&self) -> vk::Pipeline {
        self.raw
    }

    /// Where the pipeline binds.
    pub fn bind_point(&self) -> vk::PipelineBindPoint {
        self.bind_point
    }

    /// The states set while recording rather than at creation.
    pub fn dynamic_states(&self) -> &[vk::DynamicState] {
        &self.dynamic_states
    }

    /// The layout it was made with.
    pub fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, and command lists retain the
        // pipelines they bind until the GPU is done with them.
        unsafe { self.device.raw().destroy_pipeline(self.raw, None) };
    }
}

/// Create flags checked against the device and split for the create info.
pub(super) struct CheckedFlags {
    pub legacy: vk::PipelineCreateFlags,
    /// The full flags, to chain when any bit is past 32.
    pub extended: Option<vk::PipelineCreateFlags2CreateInfoKHR<'static>>,
}

/// Checks `flags` need nothing the device lacks, adds the descriptor
/// buffer flag when `layout`'s sets live in descriptor buffers, and
/// splits them.
pub(super) fn check_flags(
    device: &DeviceShared,
    layout: &PipelineLayout,
    mut flags: vk::PipelineCreateFlags2KHR,
) -> Result<CheckedFlags, PipelineError> {
    if layout.uses_descriptor_buffers() {
        flags |= vk::PipelineCreateFlags2KHR::DESCRIPTOR_BUFFER_EXT;
    }
    let no_compile = vk::PipelineCreateFlags2KHR::FAIL_ON_PIPELINE_COMPILE_REQUIRED
        | vk::PipelineCreateFlags2KHR::EARLY_RETURN_ON_FAILURE;
    let cache_control = device
        .enabled_features()
        .get::<vk::PhysicalDeviceVulkan13Features>()
        .is_some_and(|f| f.pipeline_creation_cache_control == vk::TRUE);
    if flags.intersects(no_compile) && !cache_control {
        return Err(PipelineError::FeatureNotEnabled(
            "pipelineCreationCacheControl",
        ));
    }
    let (legacy, extended) = split_flags(flags, device.maintenance5().is_some())?;
    let extended =
        extended.map(|flags| vk::PipelineCreateFlags2CreateInfoKHR::default().flags(flags));
    Ok(CheckedFlags { legacy, extended })
}

/// The one pipeline a creation call made, or its error. On an error,
/// destroys any handles the driver made anyway, so none leak.
pub(super) fn take_one(
    device: &Arc<DeviceShared>,
    result: Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
    call: &'static str,
    (bind_point, dynamic_states): (vk::PipelineBindPoint, Vec<vk::DynamicState>),
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<Pipeline>, VulkanError> {
    let raw = match result {
        Ok(pipelines) => pipelines.first().copied(),
        Err((pipelines, code)) => {
            for pipeline in pipelines.into_iter().filter(|p| *p != vk::Pipeline::null()) {
                // SAFETY: the call failed, so nothing has used the handle.
                unsafe { device.raw().destroy_pipeline(pipeline, None) };
            }
            if code == vk::Result::PIPELINE_COMPILE_REQUIRED {
                return Err(PipelineError::CompileRequired.into());
            }
            return Err(code).during(call);
        }
    };
    let raw = raw
        .filter(|p| *p != vk::Pipeline::null())
        .ok_or(PipelineError::Invalid("the driver returned no pipeline"))?;
    Ok(Arc::new(Pipeline {
        raw,
        bind_point,
        dynamic_states,
        layout: layout.clone(),
        device: device.clone(),
    }))
}
