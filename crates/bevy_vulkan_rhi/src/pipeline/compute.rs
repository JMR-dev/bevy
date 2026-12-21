//! Compute pipelines.

use alloc::sync::Arc;

use ash::vk;

use super::object::{check_flags, take_one};
use super::stage::{RawStages, StageSupport};
use super::{Pipeline, PipelineCache, PipelineError, ShaderStage};
use crate::descriptor::PipelineLayout;
use crate::error::VulkanError;

/// What a compute pipeline is made from.
#[derive(Clone, Copy, Debug)]
pub struct ComputePipelineDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The layout.
    pub layout: &'a Arc<PipelineLayout>,
    /// The compute stage.
    pub stage: ShaderStage<'a>,
    /// A cache to look in and add to.
    pub cache: Option<&'a PipelineCache>,
    /// Create flags; bits past 32 need `VK_KHR_maintenance5`, and the
    /// compile-required flags need `pipelineCreationCacheControl`.
    pub flags: vk::PipelineCreateFlags2KHR,
}

impl<'a> ComputePipelineDesc<'a> {
    /// A pipeline from `stage`, uncached and without flags.
    pub fn new(name: &'a str, layout: &'a Arc<PipelineLayout>, stage: ShaderStage<'a>) -> Self {
        Self {
            name,
            layout,
            stage,
            cache: None,
            flags: vk::PipelineCreateFlags2KHR::empty(),
        }
    }

    /// The same, looking in and adding to `cache`.
    #[must_use]
    pub fn with_cache(self, cache: &'a PipelineCache) -> Self {
        Self {
            cache: Some(cache),
            ..self
        }
    }
}

impl Pipeline {
    /// A compute pipeline. With `FAIL_ON_PIPELINE_COMPILE_REQUIRED`, a
    /// pipeline missing from the cache is [`PipelineError::CompileRequired`].
    pub fn compute(desc: &ComputePipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        if desc.stage.stage != vk::ShaderStageFlags::COMPUTE {
            return Err(PipelineError::Invalid("a compute pipeline's stage is COMPUTE").into());
        }
        let device = desc.layout.device();
        let mut flags = check_flags(device, desc.layout, desc.flags)?;
        let stages = core::slice::from_ref(&desc.stage);
        let mut raw_stages = RawStages::new(stages, &StageSupport::of(device, flags.all))?;
        let stage_infos = raw_stages.infos();
        let mut info = vk::ComputePipelineCreateInfo::default()
            .flags(flags.legacy)
            .stage(stage_infos[0])
            .layout(desc.layout.raw());
        if let Some(extended) = flags.extended.as_mut() {
            info = info.push_next(extended);
        }
        let cache = desc
            .cache
            .map_or(vk::PipelineCache::null(), PipelineCache::raw);
        // SAFETY: the infos and everything they point to outlive the call;
        // the layout and modules belong to this device.
        let result = unsafe { device.raw().create_compute_pipelines(cache, &[info], None) };
        let pipeline = take_one(
            device,
            result,
            "vkCreateComputePipelines",
            (vk::PipelineBindPoint::COMPUTE, Vec::new(), flags.all),
            desc.layout,
        )?;
        // SAFETY: the pipeline was just made on this device.
        unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
        Ok(pipeline)
    }
}
