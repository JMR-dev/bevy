//! Unit tests for tessellation state checks.

use ash::vk;

use super::graphics_check::{check_part_state, check_state, GraphicsLimits};
use super::graphics_check_tests::{limits, targets};
use super::{GraphicsState, PipelineError, ShaderStage, Tessellation};

const VERTEX: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;
const CONTROL: vk::ShaderStageFlags = vk::ShaderStageFlags::TESSELLATION_CONTROL;
const EVALUATION: vk::ShaderStageFlags = vk::ShaderStageFlags::TESSELLATION_EVALUATION;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;
const PATCHES: vk::PrimitiveTopology = vk::PrimitiveTopology::PATCH_LIST;

fn tessellated() -> [ShaderStage<'static>; 4] {
    [
        ShaderStage::inline(VERTEX, &[]),
        ShaderStage::inline(CONTROL, &[]),
        ShaderStage::inline(EVALUATION, &[]),
        ShaderStage::inline(FRAGMENT, &[]),
    ]
}

fn enabled() -> GraphicsLimits {
    let mut limits = limits();
    limits.features.tessellation_shader = vk::TRUE;
    limits.max_tessellation_patch_size = 32;
    limits
}

fn patch_state<'a>(stages: &'a [ShaderStage<'a>]) -> GraphicsState<'a> {
    let mut state = GraphicsState::new(stages, targets());
    state.primitive.topology = PATCHES;
    state.tessellation = Some(Tessellation::new(3));
    state
}

#[test]
fn tessellated_patches_pass_with_the_feature() {
    let stages = tessellated();
    let state = patch_state(&stages);
    assert_eq!(check_state(&state, &enabled()), Ok(()));
    assert_eq!(
        check_state(&state, &limits()),
        Err(PipelineError::FeatureNotEnabled("tessellationShader"))
    );
}

#[test]
fn tessellation_needs_both_stages_and_its_state() {
    let stages = tessellated();
    let evaluation_only = [stages[0], stages[2], stages[3]];
    let control_only = [stages[0], stages[1], stages[3]];
    for partial in [&evaluation_only[..], &control_only[..]] {
        assert!(matches!(
            check_state(&patch_state(partial), &enabled()),
            Err(PipelineError::Invalid(_))
        ));
    }
    let mut stateless = patch_state(&stages);
    stateless.tessellation = None;
    assert!(matches!(
        check_state(&stateless, &enabled()),
        Err(PipelineError::Invalid(_))
    ));
}

#[test]
fn patch_lists_and_tessellation_stages_go_together() {
    let stages = tessellated();
    let mut triangles = patch_state(&stages);
    triangles.primitive.topology = vk::PrimitiveTopology::TRIANGLE_LIST;
    assert!(matches!(
        check_state(&triangles, &enabled()),
        Err(PipelineError::Invalid(_))
    ));
    let plain = [stages[0], stages[3]];
    let mut untessellated = patch_state(&plain);
    assert!(matches!(
        check_state(&untessellated, &enabled()),
        Err(PipelineError::Invalid(_))
    ));
    untessellated.primitive.topology = vk::PrimitiveTopology::TRIANGLE_LIST;
    untessellated.tessellation = Some(Tessellation::new(3));
    assert!(matches!(
        check_state(&untessellated, &enabled()),
        Err(PipelineError::Invalid(_))
    ));
}

#[test]
fn patches_hold_one_to_the_largest_patch_size() {
    let stages = tessellated();
    let mut state = patch_state(&stages);
    state.tessellation = Some(Tessellation::new(0));
    assert!(matches!(
        check_state(&state, &enabled()),
        Err(PipelineError::Invalid(_))
    ));
    state.tessellation = Some(Tessellation::new(33));
    assert_eq!(
        check_state(&state, &enabled()),
        Err(PipelineError::Limit {
            what: "maxTessellationPatchSize",
            value: 33,
            max: 32,
        })
    );
    state.tessellation = Some(Tessellation::new(32));
    assert_eq!(check_state(&state, &enabled()), Ok(()));
}

#[test]
fn a_fragment_library_ignores_tessellation() {
    let fragment_only = [ShaderStage::inline(FRAGMENT, &[])];
    let state = patch_state(&fragment_only);
    let fragment = vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_SHADER;
    assert_eq!(check_part_state(&state, &limits(), fragment), Ok(()));
}
