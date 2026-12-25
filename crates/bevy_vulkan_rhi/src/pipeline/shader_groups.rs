//! Graphics pipelines with NVIDIA shader groups
//! (`VK_NV_device_generated_commands`): more sets of stages after the
//! pipeline's own, which generated commands and the recorder can switch
//! between without binding another pipeline.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::object::PipelineTraits;
use super::stage::{RawStages, StageSupport};
use super::{GraphicsState, Pipeline, PipelineError, ShaderStage};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};
use crate::error::VulkanError;

/// The pipeline's own state each group shares.
pub(super) struct GroupBase<'a> {
    pub stages: &'a [vk::PipelineShaderStageCreateInfo<'a>],
    pub vertex_input: Option<&'a vk::PipelineVertexInputStateCreateInfo<'a>>,
    pub tessellation: Option<&'a vk::PipelineTessellationStateCreateInfo<'a>>,
}

/// Checks `state`'s extra shader groups, for a pipeline that isn't a
/// library: the feature, the device's group count, and the same stage
/// kinds as the pipeline's own. Returns the flag they add.
pub(super) fn check_shader_groups(
    device: &DeviceShared,
    state: &GraphicsState<'_>,
    library: bool,
) -> Result<vk::PipelineCreateFlags2KHR, PipelineError> {
    if state.shader_groups.is_empty() {
        return Ok(vk::PipelineCreateFlags2KHR::empty());
    }
    let feature = Feature::DEVICE_GENERATED_COMMANDS;
    if !device.has(feature) {
        return Err(PipelineError::FeatureNotEnabled(feature.name()));
    }
    if library {
        return Err(PipelineError::Invalid(
            "pipeline libraries have no shader groups",
        ));
    }
    let max = extension_properties::<vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV>(
        device,
        ash::nv::device_generated_commands::NAME,
    )
    .map_or(0, |properties| properties.max_graphics_shader_group_count);
    let count = u32::try_from(state.shader_groups.len() + 1).unwrap_or(u32::MAX);
    if count > max {
        return Err(PipelineError::Limit {
            what: "maxGraphicsShaderGroupCount",
            value: count,
            max,
        });
    }
    let kinds = stage_kinds(state.stages);
    if state
        .shader_groups
        .iter()
        .any(|group| stage_kinds(group) != kinds)
    {
        return Err(PipelineError::Invalid(
            "every shader group has the pipeline's kinds of stage",
        ));
    }
    Ok(vk::PipelineCreateFlags2KHR::INDIRECT_BINDABLE_NV)
}

/// A group of `stages` sharing the pipeline's vertex input and
/// tessellation state.
fn raw_group<'a>(
    stages: &'a [vk::PipelineShaderStageCreateInfo<'a>],
    base: &GroupBase<'a>,
) -> vk::GraphicsShaderGroupCreateInfoNV<'a> {
    let mut group = vk::GraphicsShaderGroupCreateInfoNV::default().stages(stages);
    group.p_vertex_input_state = base.vertex_input.map_or(core::ptr::null(), |input| input);
    group.p_tessellation_state = base
        .tessellation
        .map_or(core::ptr::null(), |tessellation| tessellation);
    group
}

fn stage_kinds(stages: &[ShaderStage<'_>]) -> vk::ShaderStageFlags {
    stages
        .iter()
        .fold(vk::ShaderStageFlags::empty(), |all, stage| {
            all | stage.stage
        })
}

/// Makes the pipeline `info` describes through `make`, first chaining
/// `groups` after the pipeline's own stages when there are any.
pub(super) fn with_shader_groups(
    device: &DeviceShared,
    groups: &[&[ShaderStage<'_>]],
    info: vk::GraphicsPipelineCreateInfo<'_>,
    mut traits: PipelineTraits,
    base: &GroupBase<'_>,
    make: impl FnOnce(
        &vk::GraphicsPipelineCreateInfo<'_>,
        PipelineTraits,
    ) -> Result<Arc<Pipeline>, VulkanError>,
) -> Result<Arc<Pipeline>, VulkanError> {
    if groups.is_empty() {
        return make(&info, traits);
    }
    let support = StageSupport::of(device, traits.flags);
    let mut raws = groups
        .iter()
        .map(|stages| RawStages::new(stages, &support))
        .collect::<Result<Vec<_>, _>>()?;
    let stage_infos: Vec<_> = raws.iter_mut().map(RawStages::infos).collect();
    let mut raw_groups = alloc::vec![raw_group(base.stages, base)];
    raw_groups.extend(stage_infos.iter().map(|stages| raw_group(stages, base)));
    let mut groups_info =
        vk::GraphicsPipelineShaderGroupsCreateInfoNV::default().groups(&raw_groups);
    traits.group_count = raw_groups.len() as u32;
    make(&info.push_next(&mut groups_info), traits)
}
