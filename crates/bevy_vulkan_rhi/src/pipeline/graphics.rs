//! Graphics pipelines for dynamic rendering.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::graphics_check::{check_state, GraphicsLimits};
use super::object::{check_flags, take_one};
use super::stage::{RawStages, StageSupport};
use super::viewport_extras::ViewportExtraInfos;
use super::{
    ColorTarget, DepthStencil, GraphicsPipelineDesc, GraphicsState, Multisample, Pipeline,
    PipelineCache, Rasterization,
};
use crate::error::VulkanError;

/// Arrays the create infos point into.
struct Arrays {
    color_formats: Vec<vk::Format>,
    blends: Vec<vk::PipelineColorBlendAttachmentState>,
    dynamic_states: Vec<vk::DynamicState>,
    sample_mask: [u32; 2],
    sample_mask_words: usize,
}

impl Arrays {
    fn new(state: &GraphicsState<'_>) -> Self {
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
            dynamic_states,
            // Truncation splits the mask into its two 32-bit words.
            sample_mask: [mask as u32, (mask >> 32) as u32],
            sample_mask_words: samples.div_ceil(32).max(1) as usize,
        }
    }
}

impl Pipeline {
    /// A graphics pipeline for dynamic rendering into `desc`'s targets.
    /// The state is checked against the device's features and limits first.
    pub fn graphics(desc: &GraphicsPipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        let device = desc.layout.device();
        let state = &desc.state;
        check_state(state, &GraphicsLimits::of(device))?;
        let mut flags = check_flags(device, desc.layout, desc.flags)?;
        let mut raw_stages = RawStages::new(state.stages, &StageSupport::of(device, flags.all))?;
        let stage_infos = raw_stages.infos();
        let arrays = Arrays::new(state);
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(state.vertex_input.bindings)
            .vertex_attribute_descriptions(state.vertex_input.attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(state.primitive.topology)
            .primitive_restart_enable(state.primitive.restart);
        let mut extras = ViewportExtraInfos::new(&state.viewport_extras);
        let viewport = viewport_state(
            state,
            (extras.w_scaling.as_mut(), extras.exclusive.as_mut()),
        );
        let rasterization = rasterization(&state.rasterization);
        let multisample = multisample(
            &state.multisample,
            &arrays.sample_mask[..arrays.sample_mask_words],
        );
        let depth_stencil = depth_stencil(&state.depth_stencil);
        let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
            .logic_op_enable(state.targets.logic_op.is_some())
            .logic_op(state.targets.logic_op.unwrap_or(vk::LogicOp::COPY))
            .attachments(&arrays.blends);
        let dynamic =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&arrays.dynamic_states);
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .view_mask(state.targets.view_mask)
            .color_attachment_formats(&arrays.color_formats)
            .depth_attachment_format(state.targets.depth_format)
            .stencil_attachment_format(state.targets.stencil_format);
        let mut info = vk::GraphicsPipelineCreateInfo::default()
            .flags(flags.legacy)
            .stages(&stage_infos)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&rasterization)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&color_blend)
            .dynamic_state(&dynamic)
            .layout(desc.layout.raw())
            .push_next(&mut rendering);
        if let Some(extended) = flags.extended.as_mut() {
            info = info.push_next(extended);
        }
        if let Some(discard) = extras.discard.as_mut() {
            info = info.push_next(discard);
        }
        let cache = desc
            .cache
            .map_or(vk::PipelineCache::null(), PipelineCache::raw);
        // SAFETY: the state was checked against the device's features and
        // limits; the infos and what they point to outlive the call.
        let result = unsafe { device.raw().create_graphics_pipelines(cache, &[info], None) };
        let pipeline = take_one(
            device,
            result,
            "vkCreateGraphicsPipelines",
            (
                vk::PipelineBindPoint::GRAPHICS,
                arrays.dynamic_states.clone(),
                flags.all,
            ),
            desc.layout,
        )?;
        // SAFETY: the pipeline was just made on this device.
        unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
        Ok(pipeline)
    }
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
