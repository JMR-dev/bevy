//! Checks a graphics pipeline's state against Vulkan's rules and the
//! device's features and limits, before any call. No Vulkan calls.

use alloc::collections::BTreeSet;

use ash::vk;

use super::dynamic_rules::{check_dynamic_states, DynamicFeatures};
use super::mesh::check_mesh;
use super::shading_rate_state::check_shading_rates;
use super::state_rules::{any_dynamic_topology, check_state_rules, MultiviewLimits};
use super::tessellation::check_tessellation;
use super::viewport_extras::{check_viewport_extras, ViewportExtraLimits};
use super::{GraphicsState, PipelineError, ShaderStage, VertexInput};
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;
use crate::image::aspects;
use crate::shading_rate::{
    enum_rate_support, image_rate_support, shading_rate_support, EnumRateSupport, ImageRateSupport,
    ShadingRateSupport,
};

/// The features and limits graphics state is checked against.
#[derive(Clone, Debug)]
pub struct GraphicsLimits {
    /// Enabled core features.
    pub features: vk::PhysicalDeviceFeatures,
    /// Whether `multiview` is enabled.
    pub multiview: bool,
    /// What multiview allows beyond vertex and fragment shaders.
    pub multiview_limits: MultiviewLimits,
    /// Whether `primitiveTopologyListRestart` is enabled.
    pub list_restart: bool,
    /// Whether `primitiveTopologyPatchListRestart` is enabled.
    pub patch_list_restart: bool,
    /// Whether `VK_EXT_depth_range_unrestricted` is enabled.
    pub unrestricted_depth: bool,
    /// `maxColorAttachments`.
    pub max_color_attachments: u32,
    /// `maxVertexInputBindings`.
    pub max_vertex_input_bindings: u32,
    /// `maxVertexInputAttributes`.
    pub max_vertex_input_attributes: u32,
    /// `maxVertexInputAttributeOffset`.
    pub max_vertex_input_attribute_offset: u32,
    /// `maxVertexInputBindingStride`.
    pub max_vertex_input_binding_stride: u32,
    /// `maxTessellationPatchSize`.
    pub max_tessellation_patch_size: u32,
    /// `maxViewports`.
    pub max_viewports: u32,
    /// Whether `VK_EXT_mesh_shader`'s `meshShader` is enabled.
    pub mesh_shader: bool,
    /// Whether `VK_EXT_mesh_shader`'s `taskShader` is enabled.
    pub task_shader: bool,
    /// The fragment shading rates enabled and supported.
    pub shading_rate: ShadingRateSupport,
    /// The NVIDIA enum rates enabled and supported.
    pub enum_rates: EnumRateSupport,
    /// What the device enables and supports of NVIDIA shading rate images.
    pub image_rates: ImageRateSupport,
    /// The optional features dynamic states need.
    pub dynamic: DynamicFeatures,
    /// What the device allows of discard rectangles, W scaling and
    /// exclusive scissors.
    pub viewport_extras: ViewportExtraLimits,
}

impl GraphicsLimits {
    /// The device's enabled features and limits.
    pub fn of(device: &DeviceShared) -> Self {
        let limits = device.limits();
        let enabled = device.enabled_features();
        let mesh_features = enabled.get::<vk::PhysicalDeviceMeshShaderFeaturesEXT>();
        Self {
            features: enabled.core(),
            multiview: enabled.has(Feature::MULTIVIEW),
            multiview_limits: MultiviewLimits::of(device),
            list_restart: enabled.has(Feature::PRIMITIVE_TOPOLOGY_LIST_RESTART),
            patch_list_restart: enabled.has(Feature::PRIMITIVE_TOPOLOGY_PATCH_LIST_RESTART),
            unrestricted_depth: device
                .enabled_extensions()
                .contains(&ash::ext::depth_range_unrestricted::NAME),
            max_color_attachments: limits.max_color_attachments,
            max_vertex_input_bindings: limits.max_vertex_input_bindings,
            max_vertex_input_attributes: limits.max_vertex_input_attributes,
            max_vertex_input_attribute_offset: limits.max_vertex_input_attribute_offset,
            max_vertex_input_binding_stride: limits.max_vertex_input_binding_stride,
            max_viewports: limits.max_viewports,
            mesh_shader: mesh_features.is_some_and(|f| f.mesh_shader == vk::TRUE),
            task_shader: mesh_features.is_some_and(|f| f.task_shader == vk::TRUE),
            shading_rate: shading_rate_support(device),
            enum_rates: enum_rate_support(device),
            image_rates: image_rate_support(device),
            max_tessellation_patch_size: limits.max_tessellation_patch_size,
            dynamic: DynamicFeatures::of(
                enabled,
                device.enabled_extensions(),
                any_dynamic_topology(device),
            )
            .with_versions(|extension| device.extension_version(extension)),
            viewport_extras: ViewportExtraLimits::of(device),
        }
    }
}

/// Checks `state` for a complete pipeline.
#[cfg(test)]
pub fn check_state(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
) -> Result<(), PipelineError> {
    check_part_state(state, limits, super::library_parts::ALL_PARTS)
}

/// Checks `state` against Vulkan's rules and `limits`, for a pipeline
/// holding library `parts`: only parts with pre-rasterization shaders need
/// a vertex stage, and only a library of fragment shaders without them
/// needs a fragment stage.
pub fn check_part_state(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
    parts: vk::GraphicsPipelineLibraryFlagsEXT,
) -> Result<(), PipelineError> {
    check_stages(state, parts)?;
    check_vertex_input(&state.vertex_input, limits)?;
    check_multisample(state)?;
    check_targets(state, limits)?;
    check_dynamic_states(state.dynamic_states, &limits.dynamic)?;
    check_viewport_extras(
        &state.viewport_extras,
        state.viewport_count,
        &limits.viewport_extras,
    )?;
    check_tessellation(state, limits, parts)?;
    check_mesh(state, limits, parts)?;
    check_shading_rates(state, limits)?;
    check_features(state, limits)?;
    check_state_rules(state, limits, parts)
}

fn check_stages(
    state: &GraphicsState<'_>,
    parts: vk::GraphicsPipelineLibraryFlagsEXT,
) -> Result<(), PipelineError> {
    let kinds = one_of_each(state.stages)?;
    for group in state.shader_groups {
        one_of_each(group)?;
    }
    let pre_rasterization =
        parts.contains(vk::GraphicsPipelineLibraryFlagsEXT::PRE_RASTERIZATION_SHADERS);
    let geometry = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::MESH_EXT;
    if pre_rasterization && !kinds.intersects(geometry) {
        return Err(PipelineError::Invalid(
            "a graphics pipeline needs a vertex or mesh stage",
        ));
    }
    let only_fragment =
        !pre_rasterization && parts.contains(vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_SHADER);
    if only_fragment && !kinds.contains(vk::ShaderStageFlags::FRAGMENT) {
        return Err(PipelineError::Invalid(
            "a library of fragment shaders needs a fragment stage",
        ));
    }
    Ok(())
}

/// The kinds of graphics stage `stages` holds, refusing any other kind and
/// any that appears twice.
fn one_of_each(stages: &[ShaderStage<'_>]) -> Result<vk::ShaderStageFlags, PipelineError> {
    let allowed = vk::ShaderStageFlags::VERTEX
        | vk::ShaderStageFlags::TESSELLATION_CONTROL
        | vk::ShaderStageFlags::TESSELLATION_EVALUATION
        | vk::ShaderStageFlags::GEOMETRY
        | vk::ShaderStageFlags::TASK_EXT
        | vk::ShaderStageFlags::MESH_EXT
        | vk::ShaderStageFlags::FRAGMENT;
    let mut seen = vk::ShaderStageFlags::empty();
    for stage in stages {
        if stage.stage.as_raw().count_ones() != 1 || !allowed.contains(stage.stage) {
            return Err(PipelineError::Invalid(
                "graphics stages are vertex, tessellation, geometry, task, mesh and fragment",
            ));
        }
        if seen.contains(stage.stage) {
            return Err(PipelineError::Invalid("a stage appears twice"));
        }
        seen |= stage.stage;
    }
    Ok(seen)
}

pub(crate) fn check_vertex_input(
    input: &VertexInput<'_>,
    limits: &GraphicsLimits,
) -> Result<(), PipelineError> {
    let mut bindings = BTreeSet::new();
    for binding in input.bindings {
        under(
            binding.binding,
            limits.max_vertex_input_bindings,
            "maxVertexInputBindings",
        )?;
        at_most(
            binding.stride,
            limits.max_vertex_input_binding_stride,
            "maxVertexInputBindingStride",
        )?;
        if !bindings.insert(binding.binding) {
            return Err(PipelineError::Invalid("a vertex binding appears twice"));
        }
    }
    let mut locations = BTreeSet::new();
    for attribute in input.attributes {
        under(
            attribute.location,
            limits.max_vertex_input_attributes,
            "maxVertexInputAttributes",
        )?;
        at_most(
            attribute.offset,
            limits.max_vertex_input_attribute_offset,
            "maxVertexInputAttributeOffset",
        )?;
        if !bindings.contains(&attribute.binding) {
            return Err(PipelineError::Invalid(
                "a vertex attribute names an undeclared binding",
            ));
        }
        if !locations.insert(attribute.location) {
            return Err(PipelineError::Invalid(
                "a vertex attribute location appears twice",
            ));
        }
    }
    Ok(())
}

fn check_multisample(state: &GraphicsState<'_>) -> Result<(), PipelineError> {
    let multisample = &state.multisample;
    let samples = multisample.samples.as_raw();
    if samples.count_ones() != 1 || samples > vk::SampleCountFlags::TYPE_64.as_raw() {
        return Err(PipelineError::Invalid(
            "a pipeline has one sample count, of at most 64",
        ));
    }
    if multisample
        .min_sample_shading
        .is_some_and(|fraction| !(0.0..=1.0).contains(&fraction))
    {
        return Err(PipelineError::Invalid(
            "minSampleShading is between 0 and 1",
        ));
    }
    Ok(())
}

fn check_targets(state: &GraphicsState<'_>, limits: &GraphicsLimits) -> Result<(), PipelineError> {
    let targets = &state.targets;
    let colors = u32::try_from(targets.colors.len()).unwrap_or(u32::MAX);
    at_most(colors, limits.max_color_attachments, "maxColorAttachments")?;
    at_most(
        state.viewport_count.max(1),
        limits.max_viewports,
        "maxViewports",
    )?;
    if state.viewport_count == 0 {
        return Err(PipelineError::Invalid(
            "a pipeline uses at least one viewport",
        ));
    }
    let undefined = vk::Format::UNDEFINED;
    if targets.depth_format != undefined
        && !aspects(targets.depth_format).contains(vk::ImageAspectFlags::DEPTH)
    {
        return Err(PipelineError::Invalid(
            "the depth format has no depth aspect",
        ));
    }
    if targets.stencil_format != undefined
        && !aspects(targets.stencil_format).contains(vk::ImageAspectFlags::STENCIL)
    {
        return Err(PipelineError::Invalid(
            "the stencil format has no stencil aspect",
        ));
    }
    let both = targets.depth_format != undefined && targets.stencil_format != undefined;
    if both && targets.depth_format != targets.stencil_format {
        return Err(PipelineError::Invalid(
            "depth and stencil formats, when both set, are the same",
        ));
    }
    Ok(())
}

/// The first feature `state` needs that `limits` lacks.
fn check_features(state: &GraphicsState<'_>, limits: &GraphicsLimits) -> Result<(), PipelineError> {
    let features = &limits.features;
    let raster = &state.rasterization;
    // Vulkan ignores the pipeline's value of what recording sets.
    let is_fixed = |dynamic| !state.dynamic_states.contains(&dynamic);
    let clamps_bias = raster.depth_bias.is_some_and(|bias| bias.clamp != 0.0);
    let exclusive_scissors = state
        .viewport_extras
        .exclusive_scissors
        .map_or(0, <[_]>::len);
    let colors = state.targets.colors;
    let independent = colors
        .windows(2)
        .any(|pair| (pair[0].blend, pair[0].write_mask) != (pair[1].blend, pair[1].write_mask));
    let needs = [
        (
            state
                .stages
                .iter()
                .any(|s| s.stage == vk::ShaderStageFlags::GEOMETRY),
            features.geometry_shader,
            "geometryShader",
        ),
        (raster.depth_clamp, features.depth_clamp, "depthClamp"),
        (
            clamps_bias && is_fixed(vk::DynamicState::DEPTH_BIAS),
            features.depth_bias_clamp,
            "depthBiasClamp",
        ),
        (
            raster.line_width != 1.0 && is_fixed(vk::DynamicState::LINE_WIDTH),
            features.wide_lines,
            "wideLines",
        ),
        (
            state.multisample.min_sample_shading.is_some(),
            features.sample_rate_shading,
            "sampleRateShading",
        ),
        (
            state.multisample.alpha_to_one,
            features.alpha_to_one,
            "alphaToOne",
        ),
        (
            state.depth_stencil.depth_bounds.is_some(),
            features.depth_bounds,
            "depthBounds",
        ),
        (
            state.targets.logic_op.is_some(),
            features.logic_op,
            "logicOp",
        ),
        (independent, features.independent_blend, "independentBlend"),
        (
            state.viewport_count > 1 || exclusive_scissors > 1,
            features.multi_viewport,
            "multiViewport",
        ),
        (
            state.targets.view_mask != 0,
            u32::from(limits.multiview),
            "multiview",
        ),
    ];
    match needs
        .iter()
        .find(|(needed, enabled, _)| *needed && *enabled != vk::TRUE)
    {
        Some(&(_, _, feature)) => Err(PipelineError::FeatureNotEnabled(feature)),
        None => Ok(()),
    }
}

/// Checks an index or location is below a count limit.
fn under(value: u32, max: u32, what: &'static str) -> Result<(), PipelineError> {
    if value < max {
        Ok(())
    } else {
        Err(PipelineError::Limit { what, value, max })
    }
}

/// Checks a size is within a limit.
pub(super) fn at_most(value: u32, max: u32, what: &'static str) -> Result<(), PipelineError> {
    if value <= max {
        Ok(())
    } else {
        Err(PipelineError::Limit { what, value, max })
    }
}
