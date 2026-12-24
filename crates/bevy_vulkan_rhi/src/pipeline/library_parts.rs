//! Which part of a graphics pipeline library (`VK_EXT_graphics_pipeline_library`)
//! each stage and dynamic state belongs to, and which part sets can be
//! built and linked. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as P;

use super::{PipelineError, ShaderStage};

/// All four parts: what a complete pipeline holds.
pub const ALL_PARTS: P = P::from_raw(
    P::VERTEX_INPUT_INTERFACE.as_raw()
        | P::PRE_RASTERIZATION_SHADERS.as_raw()
        | P::FRAGMENT_SHADER.as_raw()
        | P::FRAGMENT_OUTPUT_INTERFACE.as_raw(),
);

/// The part a shader stage belongs to: fragment shaders to the fragment
/// shader part, every other graphics stage to pre-rasterization.
pub fn stage_parts(stage: vk::ShaderStageFlags) -> P {
    if stage == vk::ShaderStageFlags::FRAGMENT {
        P::FRAGMENT_SHADER
    } else {
        P::PRE_RASTERIZATION_SHADERS
    }
}

/// The `stages` that belong to `parts`.
pub fn stage_flags(stages: &[ShaderStage<'_>], parts: P) -> vk::ShaderStageFlags {
    stages
        .iter()
        .map(|stage| stage.stage)
        .filter(|&stage| parts.intersects(stage_parts(stage)))
        .fold(vk::ShaderStageFlags::empty(), |all, stage| all | stage)
}

/// The parts whose state a dynamic state replaces. Multisample states
/// belong to both fragment parts, which must agree on them; a state this
/// crate doesn't know is kept in every part.
pub fn dynamic_state_parts(state: S) -> P {
    match state {
        S::VERTEX_INPUT_EXT
        | S::VERTEX_INPUT_BINDING_STRIDE
        | S::PRIMITIVE_TOPOLOGY
        | S::PRIMITIVE_RESTART_ENABLE => P::VERTEX_INPUT_INTERFACE,
        S::VIEWPORT
        | S::SCISSOR
        | S::VIEWPORT_WITH_COUNT
        | S::SCISSOR_WITH_COUNT
        | S::LINE_WIDTH
        | S::DEPTH_BIAS
        | S::DEPTH_BIAS_ENABLE
        | S::CULL_MODE
        | S::FRONT_FACE
        | S::RASTERIZER_DISCARD_ENABLE
        | S::PATCH_CONTROL_POINTS_EXT
        | S::LINE_STIPPLE_KHR
        | S::DISCARD_RECTANGLE_EXT
        | S::DISCARD_RECTANGLE_ENABLE_EXT
        | S::DISCARD_RECTANGLE_MODE_EXT
        | S::VIEWPORT_W_SCALING_NV
        | S::EXCLUSIVE_SCISSOR_NV
        | S::EXCLUSIVE_SCISSOR_ENABLE_NV
        | S::TESSELLATION_DOMAIN_ORIGIN_EXT
        | S::DEPTH_CLAMP_ENABLE_EXT
        | S::POLYGON_MODE_EXT
        | S::RASTERIZATION_STREAM_EXT
        | S::CONSERVATIVE_RASTERIZATION_MODE_EXT
        | S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT
        | S::DEPTH_CLIP_ENABLE_EXT
        | S::PROVOKING_VERTEX_MODE_EXT
        | S::LINE_RASTERIZATION_MODE_EXT
        | S::LINE_STIPPLE_ENABLE_EXT
        | S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT
        | S::VIEWPORT_W_SCALING_ENABLE_NV
        | S::VIEWPORT_SWIZZLE_NV
        | S::SHADING_RATE_IMAGE_ENABLE_NV => P::PRE_RASTERIZATION_SHADERS,
        S::DEPTH_BOUNDS
        | S::STENCIL_COMPARE_MASK
        | S::STENCIL_WRITE_MASK
        | S::STENCIL_REFERENCE
        | S::DEPTH_TEST_ENABLE
        | S::DEPTH_WRITE_ENABLE
        | S::DEPTH_COMPARE_OP
        | S::DEPTH_BOUNDS_TEST_ENABLE
        | S::STENCIL_TEST_ENABLE
        | S::STENCIL_OP
        | S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV => P::FRAGMENT_SHADER,
        S::BLEND_CONSTANTS
        | S::LOGIC_OP_EXT
        | S::LOGIC_OP_ENABLE_EXT
        | S::COLOR_WRITE_ENABLE_EXT
        | S::COLOR_BLEND_ENABLE_EXT
        | S::COLOR_BLEND_EQUATION_EXT
        | S::COLOR_BLEND_ADVANCED_EXT
        | S::COLOR_WRITE_MASK_EXT
        | S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT => P::FRAGMENT_OUTPUT_INTERFACE,
        S::RASTERIZATION_SAMPLES_EXT
        | S::SAMPLE_MASK_EXT
        | S::ALPHA_TO_COVERAGE_ENABLE_EXT
        | S::ALPHA_TO_ONE_ENABLE_EXT
        | S::SAMPLE_LOCATIONS_EXT
        | S::SAMPLE_LOCATIONS_ENABLE_EXT
        | S::COVERAGE_TO_COLOR_ENABLE_NV
        | S::COVERAGE_TO_COLOR_LOCATION_NV
        | S::COVERAGE_MODULATION_MODE_NV
        | S::COVERAGE_MODULATION_TABLE_ENABLE_NV
        | S::COVERAGE_MODULATION_TABLE_NV
        | S::COVERAGE_REDUCTION_MODE_NV => P::FRAGMENT_SHADER | P::FRAGMENT_OUTPUT_INTERFACE,
        _ => ALL_PARTS,
    }
}

/// The states of `states` that belong to `parts`, in order.
pub fn keep_dynamic_states(states: &[S], parts: P) -> Vec<S> {
    states
        .iter()
        .copied()
        .filter(|&state| dynamic_state_parts(state).intersects(parts))
        .collect()
}

/// Checks a library names some parts, only known ones, and not all.
pub fn check_library_parts(parts: P) -> Result<(), PipelineError> {
    if parts.is_empty() || !ALL_PARTS.contains(parts) {
        return Err(PipelineError::Invalid(
            "a pipeline library holds some of the four known parts",
        ));
    }
    if parts == ALL_PARTS {
        return Err(PipelineError::Invalid(
            "a library of all four parts is a whole pipeline",
        ));
    }
    Ok(())
}

/// Checks libraries to link hold every part exactly once.
pub fn check_link_parts(libraries: &[P]) -> Result<(), PipelineError> {
    let mut seen = P::empty();
    for &parts in libraries {
        check_library_parts(parts)?;
        if seen.intersects(parts) {
            return Err(PipelineError::Invalid("two libraries hold the same part"));
        }
        seen |= parts;
    }
    if seen != ALL_PARTS {
        return Err(PipelineError::Invalid(
            "a linked pipeline needs all four library parts",
        ));
    }
    Ok(())
}
