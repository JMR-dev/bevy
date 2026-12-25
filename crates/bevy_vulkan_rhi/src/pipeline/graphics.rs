//! Graphics pipelines, for dynamic rendering or a render pass subpass.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;

use super::flag_rules::PipelineKind;
use super::format_rules::{check_formats, check_subpass_colors};
use super::graphics_check::{check_part_state, GraphicsLimits};
use super::library_parts::{keep_dynamic_states, stage_flags, stage_parts, ALL_PARTS};
use super::mesh::has_mesh_stage;
use super::mode_rules::check_modes;
use super::object::{check_flags, take_one, CheckedFlags, PipelineTraits};
use super::shader_groups::{check_shader_groups, with_shader_groups, GroupBase};
use super::shading_rate_state::{
    chain_pipeline_rates, chain_viewport_rates, RateArrays, RateInfos,
};
use super::stage::{any_by_identifier, RawStages, StageSupport};
use super::state_rules::{any_dynamic_topology, check_multiview_stages};
use super::tessellation::fixed_topology;
use super::viewport_extras::ViewportExtraInfos;
use super::{
    ColorTarget, DepthStencil, GraphicsPipelineDesc, GraphicsState, Multisample, MultiviewLimits,
    Pipeline, PipelineCache, PipelineError, Rasterization, ShaderStage, Subpass,
};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, mixed_samples, DeviceShared};
use crate::error::VulkanError;
use crate::image::all_features;
use crate::render_pass::{
    check_listed_mix, check_pipeline_samples, check_subpass_target, PipelineSamples, SampleMixing,
    SubpassSamples,
};

/// Arrays the create infos point into.
struct Arrays {
    color_formats: Vec<vk::Format>,
    blends: Vec<vk::PipelineColorBlendAttachmentState>,
    dynamic_states: Vec<vk::DynamicState>,
    sample_mask: [u32; 2],
    sample_mask_words: usize,
}

impl Arrays {
    fn new(state: &GraphicsState<'_>, parts: Parts) -> Self {
        // Fixed-count viewports and scissors are always dynamic, unless the
        // state makes their counts dynamic too.
        let mut dynamic_states = if counted_viewports(state) {
            Vec::new()
        } else {
            vec![vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]
        };
        for dynamic in state.dynamic_states {
            if !dynamic_states.contains(dynamic) {
                dynamic_states.push(*dynamic);
            }
        }
        let mask = state.multisample.sample_mask;
        let samples = state.multisample.samples.as_raw();
        Self {
            color_formats: state
                .targets
                .colors
                .iter()
                .map(|target| target.format)
                .collect(),
            blends: state.targets.colors.iter().map(blend_attachment).collect(),
            dynamic_states: keep_dynamic_states(&dynamic_states, parts),
            // Truncation splits the mask into its two 32-bit words.
            sample_mask: [mask as u32, (mask >> 32) as u32],
            sample_mask_words: samples.div_ceil(32).max(1) as usize,
        }
    }
}

/// The create infos that chain nothing, built from the state and arrays.
struct FixedStates<'a> {
    vertex_input: vk::PipelineVertexInputStateCreateInfo<'a>,
    input_assembly: vk::PipelineInputAssemblyStateCreateInfo<'a>,
    rasterization: vk::PipelineRasterizationStateCreateInfo<'a>,
    multisample: vk::PipelineMultisampleStateCreateInfo<'a>,
    depth_stencil: vk::PipelineDepthStencilStateCreateInfo<'a>,
    color_blend: vk::PipelineColorBlendStateCreateInfo<'a>,
    dynamic: vk::PipelineDynamicStateCreateInfo<'a>,
}

impl<'a> FixedStates<'a> {
    fn new(state: &'a GraphicsState<'a>, arrays: &'a Arrays) -> Self {
        Self {
            vertex_input: vk::PipelineVertexInputStateCreateInfo::default()
                .vertex_binding_descriptions(state.vertex_input.bindings)
                .vertex_attribute_descriptions(state.vertex_input.attributes),
            input_assembly: vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(state.primitive.topology)
                .primitive_restart_enable(state.primitive.restart),
            rasterization: rasterization(&state.rasterization),
            multisample: multisample(
                &state.multisample,
                &arrays.sample_mask[..arrays.sample_mask_words],
            ),
            depth_stencil: depth_stencil(&state.depth_stencil),
            color_blend: vk::PipelineColorBlendStateCreateInfo::default()
                .logic_op_enable(state.targets.logic_op.is_some())
                .logic_op(state.targets.logic_op.unwrap_or(vk::LogicOp::COPY))
                .attachments(&arrays.blends),
            dynamic: vk::PipelineDynamicStateCreateInfo::default()
                .dynamic_states(&arrays.dynamic_states),
        }
    }
}

impl Pipeline {
    /// A graphics pipeline for dynamic rendering into `desc`'s targets.
    /// The state is checked against the device's features and limits first.
    ///
    /// # Safety
    ///
    /// As for [`Self::compute`], for each stage, those of shader groups
    /// included. The stages must also fit each other and the state: each
    /// reads only what the one before it writes, the vertex shader reads
    /// only attributes of the vertex input, and the fragment shader writes
    /// values of its targets' types.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{GraphicsPipelineDesc, Pipeline};
    /// # fn make(desc: &GraphicsPipelineDesc<'_>) {
    /// Pipeline::graphics(desc);
    /// # }
    /// ```
    pub unsafe fn graphics(desc: &GraphicsPipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: the caller vouches for the stages.
        unsafe { create_graphics(desc, None) }
    }
}

/// A graphics pipeline, or with `library` a pipeline library holding those
/// parts of `desc`: only their stages and dynamic states are passed on.
///
/// # Safety
///
/// As for [`Pipeline::graphics`], for the parts made.
pub(super) unsafe fn create_graphics(
    desc: &GraphicsPipelineDesc<'_>,
    library: Option<Parts>,
) -> Result<Arc<Pipeline>, VulkanError> {
    let device = desc.layout.device();
    let state = &desc.state;
    let parts = library.unwrap_or(ALL_PARTS);
    let mut flags = check_graphics(desc, library)?;
    let stages = stages_in(state.stages, parts);
    let mut raw_stages = RawStages::new(&stages, &StageSupport::of(device, flags.all))?;
    let stage_infos = raw_stages.infos();
    let arrays = Arrays::new(state, parts);
    let fixed = FixedStates::new(state, &arrays);
    let mut extras = ViewportExtraInfos::new(&state.viewport_extras);
    let rate_arrays = RateArrays::new(state);
    let mut rates = RateInfos::new(state, &rate_arrays);
    let viewport = chain_viewport_rates(
        viewport_state(
            state,
            (extras.w_scaling.as_mut(), extras.exclusive.as_mut()),
        ),
        rates.image.as_mut(),
        rates.coarse.as_mut(),
    );
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .view_mask(state.targets.view_mask)
        .color_attachment_formats(&arrays.color_formats)
        .depth_attachment_format(state.targets.depth_format)
        .stencil_attachment_format(state.targets.stencil_format);
    let mut library_info =
        library.map(|parts| vk::GraphicsPipelineLibraryCreateInfoEXT::default().flags(parts));
    let mut origin = vk::PipelineTessellationDomainOriginStateCreateInfo::default();
    let tessellation = state.tessellation.map(|tessellation| {
        origin.domain_origin = tessellation.domain_origin;
        vk::PipelineTessellationStateCreateInfo::default()
            .patch_control_points(tessellation.patch_control_points)
            .push_next(&mut origin)
    });
    let mut info = vk::GraphicsPipelineCreateInfo::default()
        .flags(flags.legacy)
        .stages(&stage_infos)
        .viewport_state(&viewport)
        .rasterization_state(&fixed.rasterization)
        .multisample_state(&fixed.multisample)
        .depth_stencil_state(&fixed.depth_stencil)
        .color_blend_state(&fixed.color_blend)
        .dynamic_state(&fixed.dynamic)
        .layout(desc.layout.raw());
    info = match desc.subpass {
        Some(subpass) => info
            .render_pass(subpass.render_pass.raw())
            .subpass(subpass.index),
        None => info.push_next(&mut rendering),
    };
    if let Some(extended) = flags.extended.as_mut() {
        info = info.push_next(extended);
    }
    if let Some(discard) = extras.discard.as_mut() {
        info = info.push_next(discard);
    }
    info = chain_pipeline_rates(info, rates.fragment.as_mut(), rates.enums.as_mut());
    if let Some(library_info) = library_info.as_mut() {
        info = info.push_next(library_info);
    }
    if let Some(tessellation) = tessellation.as_ref() {
        info = info.tessellation_state(tessellation);
    }
    // Mesh shaders make their own primitives, from no vertex input.
    if !has_mesh_stage(&stages) {
        info = info
            .vertex_input_state(&fixed.vertex_input)
            .input_assembly_state(&fixed.input_assembly);
    }
    let mut traits = PipelineTraits::graphics(arrays.dynamic_states.clone(), flags.all);
    traits.by_identifier = any_by_identifier(&stages);
    traits.stages = stage_flags(&stages, parts);
    if !has_mesh_stage(&stages) && parts.contains(Parts::VERTEX_INPUT_INTERFACE) {
        traits.topology = fixed_topology(state, any_dynamic_topology(device));
    }
    let base = GroupBase {
        stages: &stage_infos,
        vertex_input: (!has_mesh_stage(&stages)).then_some(&fixed.vertex_input),
        tessellation: tessellation.as_ref(),
    };
    let make = |info: &vk::GraphicsPipelineCreateInfo<'_>, traits| {
        // SAFETY: the caller vouches for the stages, and `info` is `desc`'s.
        unsafe { make_graphics(desc, info, traits) }
    };
    with_shader_groups(device, state.shader_groups, info, traits, &base, make)
}

/// Creates the pipeline `info` describes, in `desc`'s cache, and names it.
///
/// # Safety
///
/// `info` must be `desc`'s, checked, and its stages as for
/// [`Pipeline::graphics`].
unsafe fn make_graphics(
    desc: &GraphicsPipelineDesc<'_>,
    info: &vk::GraphicsPipelineCreateInfo<'_>,
    traits: PipelineTraits,
) -> Result<Arc<Pipeline>, VulkanError> {
    let device = desc.layout.device();
    let cache = PipelineCache::in_use(desc.cache, device)?;
    // SAFETY: the state was checked against the device's features and
    // limits, and the caller vouches for the stages; the infos and what
    // they point to outlive the call.
    let result = unsafe {
        device
            .raw()
            .create_graphics_pipelines(cache.raw(), core::slice::from_ref(info), None)
    };
    let pipeline = take_one(
        device,
        result,
        "vkCreateGraphicsPipelines",
        traits,
        desc.layout,
    )?;
    // SAFETY: the pipeline was just made on this device.
    unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
    Ok(pipeline)
}

/// Checks `desc` for a pipeline or `library`, and its flags with the
/// library flag added for a library.
fn check_graphics(
    desc: &GraphicsPipelineDesc<'_>,
    library: Option<Parts>,
) -> Result<CheckedFlags, VulkanError> {
    let device = desc.layout.device();
    let parts = library.unwrap_or(ALL_PARTS);
    check_part_state(&desc.state, &GraphicsLimits::of(device), parts)?;
    let advanced = extension_properties(device, ash::ext::blend_operation_advanced::NAME);
    let has = |needed| device.has(needed);
    check_modes(&desc.state, parts, has, advanced.as_ref())?;
    check_formats(&desc.state, parts, desc.subpass.is_none(), |format| {
        all_features(device, format)
    })?;
    if let Some(subpass) = desc.subpass {
        check_subpass(device, &subpass, &desc.state, parts)?;
    }
    let (kind, library_flag) = match library {
        Some(_) => (
            PipelineKind::GraphicsLibrary,
            vk::PipelineCreateFlags2KHR::LIBRARY,
        ),
        None => (PipelineKind::Graphics, vk::PipelineCreateFlags2KHR::empty()),
    };
    let group_flag = check_shader_groups(device, &desc.state, library.is_some())?;
    let stages = desc
        .state
        .shader_groups
        .iter()
        .fold(stage_flags(desc.state.stages, parts), |all, group| {
            all | stage_flags(group, parts)
        });
    desc.layout
        .require_resources_for(stages, desc.color_count(parts))?;
    let added = library_flag | group_flag;
    Ok(check_flags(desc.layout, kind, desc.flags, added)?)
}

/// Checks a pipeline holding `parts` of `state` can draw into `subpass`.
fn check_subpass(
    device: &DeviceShared,
    subpass: &Subpass<'_>,
    state: &GraphicsState<'_>,
    parts: Parts,
) -> Result<(), VulkanError> {
    let refusal = PipelineError::Invalid("the render pass is from another device");
    device.require_same(subpass.render_pass.device(), refusal)?;
    let blended = u32::try_from(state.targets.colors.len()).unwrap_or(u32::MAX);
    let targets = check_subpass_target(
        subpass.render_pass.subpass_targets(),
        subpass.index,
        blended,
        state.targets.view_mask,
    )?;
    if parts.contains(Parts::PRE_RASTERIZATION_SHADERS) {
        let limits = MultiviewLimits::of(device);
        check_multiview_stages(state.stages, targets.view_mask, &limits)?;
    }
    check_subpass_colors(state, parts, &targets.color_formats, |format| {
        all_features(device, format)
    })?;
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::RASTERIZATION_SAMPLES_EXT);
    if dynamic || !parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) {
        return Ok(());
    }
    let samples = PipelineSamples {
        count: state.multisample.samples,
        tests_depth_stencil: tests_depth_stencil(state),
    };
    let unattached = device.limits().framebuffer_no_attachments_sample_counts;
    let mixing = SampleMixing::of(|needed| device.has(needed));
    check_pipeline_samples(samples, targets.samples, mixing, unattached)?;
    check_coverage_reduction(device, state, targets.samples)
}

/// Checks the device can reduce the coverage of `state`'s samples to those of the
/// `subpass`, if it lists what it can with `coverageReductionMode`.
fn check_coverage_reduction(
    device: &DeviceShared,
    state: &GraphicsState<'_>,
    subpass: SubpassSamples,
) -> Result<(), VulkanError> {
    if !device.has(Feature::COVERAGE_REDUCTION_MODE) {
        return Ok(());
    }
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::COVERAGE_REDUCTION_MODE_NV);
    // Pipelines here don't choose a static mode, and this is NVIDIA's default.
    let mode = (!dynamic).then_some(vk::CoverageReductionModeNV::MERGE);
    let listed = mixed_samples(device)?.unwrap_or_default();
    check_listed_mix(state.multisample.samples, subpass, mode, &listed)?;
    Ok(())
}

/// Whether `state` always tests depth, depth bounds or stencil. Tests left
/// to recording don't count.
fn tests_depth_stencil(state: &GraphicsState<'_>) -> bool {
    use vk::DynamicState as D;
    let tests = &state.depth_stencil;
    [
        (tests.depth_compare.is_some(), D::DEPTH_TEST_ENABLE),
        (tests.stencil.is_some(), D::STENCIL_TEST_ENABLE),
        (tests.depth_bounds.is_some(), D::DEPTH_BOUNDS_TEST_ENABLE),
    ]
    .iter()
    .any(|(on, dynamic)| *on && !state.dynamic_states.contains(dynamic))
}

/// The stages that belong to `parts`.
fn stages_in<'a>(stages: &[ShaderStage<'a>], parts: Parts) -> Vec<ShaderStage<'a>> {
    stages
        .iter()
        .copied()
        .filter(|stage| parts.intersects(stage_parts(stage.stage)))
        .collect()
}

/// The viewport state, with W scaling and exclusive scissors chained.
/// Counted viewports and scissors leave their counts to recording.
fn viewport_state<'a>(
    state: &GraphicsState<'_>,
    (w_scaling, exclusive): (
        Option<&'a mut vk::PipelineViewportWScalingStateCreateInfoNV<'_>>,
        Option<&'a mut vk::PipelineViewportExclusiveScissorStateCreateInfoNV<'_>>,
    ),
) -> vk::PipelineViewportStateCreateInfo<'a> {
    let count = if counted_viewports(state) {
        0
    } else {
        state.viewport_count
    };
    let mut viewport = vk::PipelineViewportStateCreateInfo {
        viewport_count: count,
        scissor_count: count,
        ..Default::default()
    };
    if let Some(w_scaling) = w_scaling {
        viewport = viewport.push_next(w_scaling);
    }
    if let Some(exclusive) = exclusive {
        viewport = viewport.push_next(exclusive);
    }
    viewport
}

fn rasterization(state: &Rasterization) -> vk::PipelineRasterizationStateCreateInfo<'static> {
    let bias = state.depth_bias.unwrap_or_default();
    vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(state.polygon_mode)
        .cull_mode(state.cull_mode)
        .front_face(state.front_face)
        .depth_clamp_enable(state.depth_clamp)
        .depth_bias_enable(state.depth_bias.is_some())
        .depth_bias_constant_factor(bias.constant)
        .depth_bias_clamp(bias.clamp)
        .depth_bias_slope_factor(bias.slope)
        .line_width(state.line_width)
}

fn multisample<'a>(
    state: &Multisample,
    mask: &'a [u32],
) -> vk::PipelineMultisampleStateCreateInfo<'a> {
    vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(state.samples)
        .sample_shading_enable(state.min_sample_shading.is_some())
        .min_sample_shading(state.min_sample_shading.unwrap_or(0.0))
        .sample_mask(mask)
        .alpha_to_coverage_enable(state.alpha_to_coverage)
        .alpha_to_one_enable(state.alpha_to_one)
}

fn depth_stencil(state: &DepthStencil) -> vk::PipelineDepthStencilStateCreateInfo<'static> {
    let (front, back) = state.stencil.unwrap_or_default();
    let (min_bounds, max_bounds) = state.depth_bounds.unwrap_or((0.0, 1.0));
    vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(state.depth_compare.is_some())
        .depth_compare_op(state.depth_compare.unwrap_or(vk::CompareOp::ALWAYS))
        .depth_write_enable(state.depth_write)
        .stencil_test_enable(state.stencil.is_some())
        .front(front)
        .back(back)
        .depth_bounds_test_enable(state.depth_bounds.is_some())
        .min_depth_bounds(min_bounds)
        .max_depth_bounds(max_bounds)
}

fn blend_attachment(target: &ColorTarget) -> vk::PipelineColorBlendAttachmentState {
    let attachment =
        vk::PipelineColorBlendAttachmentState::default().color_write_mask(target.write_mask);
    match target.blend {
        Some(blend) => attachment
            .blend_enable(true)
            .src_color_blend_factor(blend.color.src)
            .dst_color_blend_factor(blend.color.dst)
            .color_blend_op(blend.color.op)
            .src_alpha_blend_factor(blend.alpha.src)
            .dst_alpha_blend_factor(blend.alpha.dst)
            .alpha_blend_op(blend.alpha.op),
        None => attachment,
    }
}

/// Whether `state` sets viewport and scissor counts while recording.
fn counted_viewports(state: &GraphicsState<'_>) -> bool {
    state
        .dynamic_states
        .contains(&vk::DynamicState::VIEWPORT_WITH_COUNT)
}
