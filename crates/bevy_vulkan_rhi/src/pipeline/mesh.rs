//! Checks for mesh shading state: task and mesh stages in place of the
//! vertex, tessellation and geometry stages, their features, and no
//! vertex input.

use ash::vk;

use super::graphics_check::GraphicsLimits;
use super::{GraphicsState, PipelineError, ShaderStage};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;
type Stage = vk::ShaderStageFlags;

/// The stages a mesh pipeline goes without.
const VERTEX_STAGES: Stage = Stage::from_raw(
    Stage::VERTEX.as_raw()
        | Stage::TESSELLATION_CONTROL.as_raw()
        | Stage::TESSELLATION_EVALUATION.as_raw()
        | Stage::GEOMETRY.as_raw(),
);

/// Dynamic states that set vertex input, which a mesh pipeline has none of.
const VERTEX_INPUT_STATES: [vk::DynamicState; 5] = [
    vk::DynamicState::PRIMITIVE_TOPOLOGY,
    vk::DynamicState::PRIMITIVE_RESTART_ENABLE,
    vk::DynamicState::VERTEX_INPUT_BINDING_STRIDE,
    vk::DynamicState::VERTEX_INPUT_EXT,
    vk::DynamicState::PATCH_CONTROL_POINTS_EXT,
];

/// Whether `stages` include a mesh stage, making theirs a mesh pipeline.
pub(super) fn has_mesh_stage(stages: &[ShaderStage<'_>]) -> bool {
    stages.iter().any(|stage| stage.stage == Stage::MESH_EXT)
}

/// Whether a pipeline or library with `parts` of `stages` takes its
/// primitives from a mesh stage. A library without the pre-rasterization
/// part leaves the stage out, so its vertex input counts.
pub(super) fn draws_meshes(stages: &[ShaderStage<'_>], parts: Parts) -> bool {
    parts.contains(Parts::PRE_RASTERIZATION_SHADERS) && has_mesh_stage(stages)
}

/// Checks the task and mesh stages of `state` and what goes with them,
/// for the library `parts` it describes.
pub(super) fn check_mesh(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
    parts: Parts,
) -> Result<(), PipelineError> {
    if !parts.contains(Parts::PRE_RASTERIZATION_SHADERS) {
        return Ok(());
    }
    let seen = state
        .stages
        .iter()
        .fold(Stage::empty(), |seen, stage| seen | stage.stage);
    let task = seen.contains(Stage::TASK_EXT);
    if task && !seen.contains(Stage::MESH_EXT) {
        return Err(PipelineError::Invalid("a task stage needs a mesh stage"));
    }
    if !seen.contains(Stage::MESH_EXT) {
        return Ok(());
    }
    if seen.intersects(VERTEX_STAGES) {
        return Err(PipelineError::Invalid(
            "mesh stages replace the vertex, tessellation and geometry stages",
        ));
    }
    require(limits.mesh_shader, "meshShader")?;
    if task {
        require(limits.task_shader, "taskShader")?;
    }
    check_no_vertex_input(state)
}

fn check_no_vertex_input(state: &GraphicsState<'_>) -> Result<(), PipelineError> {
    let input = &state.vertex_input;
    let dynamic_input = state
        .dynamic_states
        .iter()
        .any(|state| VERTEX_INPUT_STATES.contains(state));
    if !input.bindings.is_empty() || !input.attributes.is_empty() || dynamic_input {
        return Err(PipelineError::Invalid(
            "mesh pipelines take no vertex input",
        ));
    }
    Ok(())
}

fn require(enabled: bool, feature: &'static str) -> Result<(), PipelineError> {
    if enabled {
        Ok(())
    } else {
        Err(PipelineError::FeatureNotEnabled(feature))
    }
}
