//! Compute pipelines.

use alloc::sync::Arc;

use ash::vk;

use super::flag_rules::PipelineKind;
use super::object::{check_flags, take_one, PipelineTraits};
use super::stage::{RawStages, StageSupport};
use super::{Pipeline, PipelineCache, PipelineError, ShaderStage};
use crate::buffer::Buffer;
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
    ///
    /// # Safety
    ///
    /// The stage must fit its module and the layout, which nothing checks
    /// and drivers trust:
    ///
    /// - The module has an entry point of the stage's name, for that stage.
    /// - Each specialization constant has the size the module gives it, and
    ///   the module is still valid for the device with them set.
    /// - The layout has every resource the shader declares, for that stage,
    ///   with the same descriptor type and at least as many descriptors.
    /// - The layout's push constant range for the stage holds the shader's
    ///   whole block.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{ComputePipelineDesc, Pipeline};
    /// # fn make(desc: &ComputePipelineDesc<'_>) {
    /// Pipeline::compute(desc);
    /// # }
    /// ```
    pub unsafe fn compute(desc: &ComputePipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: the caller vouches for the stage.
        unsafe { create_compute(desc, None) }
    }
}

/// Metadata for a compute pipeline generated commands can bind: where it
/// goes, and the buffer holding it, which the pipeline keeps alive.
pub(super) struct Metadata<'a> {
    pub info: vk::ComputePipelineIndirectBufferInfoNV<'a>,
    pub buffer: Arc<Buffer>,
}

/// Makes the pipeline `desc` describes, indirectly bindable when given
/// `metadata`.
///
/// # Safety
///
/// As for [`Pipeline::compute`].
pub(super) unsafe fn create_compute(
    desc: &ComputePipelineDesc<'_>,
    metadata: Option<Metadata<'_>>,
) -> Result<Arc<Pipeline>, VulkanError> {
    let (mut info_next, buffer) = metadata.map_or((None, None), |m| (Some(m.info), Some(m.buffer)));
    let extra = if info_next.is_some() {
        vk::PipelineCreateFlags2KHR::INDIRECT_BINDABLE_NV
    } else {
        vk::PipelineCreateFlags2KHR::empty()
    };
    let device = desc.layout.device();
    let cache = PipelineCache::in_use(desc.cache, device)?;
    with_compute_info(desc, extra, info_next.as_mut(), |info, all_flags| {
        // SAFETY: the infos and everything they point to outlive the call;
        // the layout and modules belong to this device, and the caller
        // vouches that they fit each other.
        let result = unsafe {
            device
                .raw()
                .create_compute_pipelines(cache.raw(), &[*info], None)
        };
        let traits = PipelineTraits::compute(all_flags).with_metadata(buffer);
        let pipeline = take_one(
            device,
            result,
            "vkCreateComputePipelines",
            traits,
            desc.layout,
        )?;
        // SAFETY: the pipeline was just made on this device.
        unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
        Ok(pipeline)
    })
}

/// Calls `use_info` with the create info for `desc`, with `extra` flags
/// and `metadata` chained when given.
pub(super) fn with_compute_info<T>(
    desc: &ComputePipelineDesc<'_>,
    extra: vk::PipelineCreateFlags2KHR,
    metadata: Option<&mut vk::ComputePipelineIndirectBufferInfoNV<'_>>,
    use_info: impl FnOnce(
        &vk::ComputePipelineCreateInfo<'_>,
        vk::PipelineCreateFlags2KHR,
    ) -> Result<T, VulkanError>,
) -> Result<T, VulkanError> {
    if desc.stage.stage != vk::ShaderStageFlags::COMPUTE {
        return Err(PipelineError::Invalid("a compute pipeline's stage is COMPUTE").into());
    }
    let device = desc.layout.device();
    desc.layout.require_resources_for(desc.stage.stage, 0)?;
    let mut flags = check_flags(desc.layout, PipelineKind::Compute, desc.flags, extra)?;
    let all_flags = flags.all;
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
    if let Some(metadata) = metadata {
        info = info.push_next(metadata);
    }
    use_info(&info, all_flags)
}
