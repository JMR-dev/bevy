//! Unit tests for mesh pipeline checks.

use ash::vk;

use super::graphics_check::{check_part_state, check_state, GraphicsLimits};
use super::graphics_check_tests::{limits, targets};
use super::triangle_scene::BINDINGS;
use super::{GraphicsState, PipelineError, ShaderStage};
use crate::pipeline::test_modules::empty_stage;

const TASK: vk::ShaderStageFlags = vk::ShaderStageFlags::TASK_EXT;
const MESH: vk::ShaderStageFlags = vk::ShaderStageFlags::MESH_EXT;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;

fn stages(stages: &[vk::ShaderStageFlags]) -> Vec<ShaderStage<'static>> {
    stages.iter().map(|&stage| empty_stage(stage)).collect()
}

fn enabled() -> GraphicsLimits {
    let mut limits = limits();
    limits.mesh_shader = true;
    limits.task_shader = true;
    limits
}

fn invalid(state: &GraphicsState<'_>) -> bool {
    matches!(
        check_state(state, &enabled()),
        Err(PipelineError::Invalid(_))
    )
}

#[test]
fn mesh_stages_need_mesh_shaders_enabled() {
    let mesh = stages(&[MESH, FRAGMENT]);
    let state = GraphicsState::new(&mesh, targets());
    assert_eq!(
        check_state(&state, &limits()),
        Err(PipelineError::FeatureNotEnabled("meshShader"))
    );
    assert_eq!(check_state(&state, &enabled()), Ok(()));
}

#[test]
fn task_stages_need_their_feature_and_a_mesh_stage() {
    let with_task = stages(&[TASK, MESH, FRAGMENT]);
    let state = GraphicsState::new(&with_task, targets());
    let mut mesh_only = enabled();
    mesh_only.task_shader = false;
    assert_eq!(
        check_state(&state, &mesh_only),
        Err(PipelineError::FeatureNotEnabled("taskShader"))
    );
    assert_eq!(check_state(&state, &enabled()), Ok(()));
    let task_alone = stages(&[TASK, FRAGMENT]);
    assert!(invalid(&GraphicsState::new(&task_alone, targets())));
}

#[test]
fn mesh_stages_replace_the_vertex_stages() {
    let mut everything = enabled();
    everything.features.geometry_shader = vk::TRUE;
    let geometry = vk::ShaderStageFlags::GEOMETRY;
    for mixed in [
        stages(&[vk::ShaderStageFlags::VERTEX, MESH, FRAGMENT]),
        stages(&[MESH, geometry, FRAGMENT]),
        stages(&[vk::ShaderStageFlags::VERTEX, TASK, FRAGMENT]),
    ] {
        let state = GraphicsState::new(&mixed, targets());
        assert!(matches!(
            check_state(&state, &everything),
            Err(PipelineError::Invalid(_))
        ));
    }
}

#[test]
fn mesh_pipelines_take_no_vertex_input() {
    let mesh = stages(&[MESH, FRAGMENT]);
    let mut with_bindings = GraphicsState::new(&mesh, targets());
    with_bindings.vertex_input.bindings = &BINDINGS;
    assert!(invalid(&with_bindings));
    for vertex_state in [
        vk::DynamicState::PRIMITIVE_TOPOLOGY,
        vk::DynamicState::PRIMITIVE_RESTART_ENABLE,
        vk::DynamicState::VERTEX_INPUT_BINDING_STRIDE,
    ] {
        let dynamic = [vertex_state];
        let mut state = GraphicsState::new(&mesh, targets());
        state.dynamic_states = &dynamic;
        assert!(invalid(&state), "{vertex_state:?}");
    }
}

#[test]
fn mesh_libraries_hold_their_stages_in_pre_rasterization() {
    let mesh = stages(&[MESH]);
    let state = GraphicsState::new(&mesh, targets());
    let parts = vk::GraphicsPipelineLibraryFlagsEXT::PRE_RASTERIZATION_SHADERS;
    assert_eq!(check_part_state(&state, &enabled(), parts), Ok(()));
}
