//! Unit tests for splitting graphics state into pipeline library parts.

use ash::vk;
use ash::vk::DynamicState as S;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as P;

use super::library_parts::{
    check_library_parts, check_link_parts, dynamic_state_parts, keep_dynamic_states, stage_parts,
    ALL_PARTS,
};
use super::PipelineError;

#[test]
fn shader_stages_belong_to_the_shader_parts() {
    assert_eq!(
        stage_parts(vk::ShaderStageFlags::VERTEX),
        P::PRE_RASTERIZATION_SHADERS
    );
    assert_eq!(
        stage_parts(vk::ShaderStageFlags::GEOMETRY),
        P::PRE_RASTERIZATION_SHADERS
    );
    assert_eq!(
        stage_parts(vk::ShaderStageFlags::FRAGMENT),
        P::FRAGMENT_SHADER
    );
}

#[test]
fn each_dynamic_state_belongs_to_the_part_whose_state_it_replaces() {
    let cases = [
        (S::PRIMITIVE_TOPOLOGY, P::VERTEX_INPUT_INTERFACE),
        (S::VERTEX_INPUT_EXT, P::VERTEX_INPUT_INTERFACE),
        (S::VIEWPORT, P::PRE_RASTERIZATION_SHADERS),
        (S::CULL_MODE, P::PRE_RASTERIZATION_SHADERS),
        (S::POLYGON_MODE_EXT, P::PRE_RASTERIZATION_SHADERS),
        (S::DEPTH_TEST_ENABLE, P::FRAGMENT_SHADER),
        (S::STENCIL_REFERENCE, P::FRAGMENT_SHADER),
        (S::BLEND_CONSTANTS, P::FRAGMENT_OUTPUT_INTERFACE),
        (S::COLOR_WRITE_MASK_EXT, P::FRAGMENT_OUTPUT_INTERFACE),
        (
            S::RASTERIZATION_SAMPLES_EXT,
            P::FRAGMENT_SHADER | P::FRAGMENT_OUTPUT_INTERFACE,
        ),
    ];
    for (state, parts) in cases {
        assert_eq!(dynamic_state_parts(state), parts, "{state:?}");
    }
    assert_eq!(dynamic_state_parts(S::from_raw(i32::MAX)), ALL_PARTS);
}

#[test]
fn libraries_keep_only_the_dynamic_states_of_their_parts() {
    let states = [
        S::VIEWPORT,
        S::SCISSOR,
        S::DEPTH_TEST_ENABLE,
        S::BLEND_CONSTANTS,
    ];
    assert_eq!(
        keep_dynamic_states(&states, P::FRAGMENT_OUTPUT_INTERFACE),
        [S::BLEND_CONSTANTS]
    );
    assert_eq!(
        keep_dynamic_states(&states, P::PRE_RASTERIZATION_SHADERS | P::FRAGMENT_SHADER),
        [S::VIEWPORT, S::SCISSOR, S::DEPTH_TEST_ENABLE]
    );
    assert_eq!(keep_dynamic_states(&states, ALL_PARTS), states);
}

#[test]
fn a_library_has_some_parts_and_only_known_ones() {
    assert!(check_library_parts(P::FRAGMENT_SHADER).is_ok());
    assert_eq!(
        check_library_parts(ALL_PARTS),
        Err(PipelineError::Invalid(
            "a library of all four parts is a whole pipeline"
        ))
    );
    assert!(matches!(
        check_library_parts(P::empty()),
        Err(PipelineError::Invalid(_))
    ));
    assert!(matches!(
        check_library_parts(P::from_raw(1 << 7)),
        Err(PipelineError::Invalid(_))
    ));
}

#[test]
fn linking_needs_every_part_exactly_once() {
    let split = [
        P::VERTEX_INPUT_INTERFACE,
        P::PRE_RASTERIZATION_SHADERS,
        P::FRAGMENT_SHADER,
        P::FRAGMENT_OUTPUT_INTERFACE,
    ];
    assert!(check_link_parts(&split).is_ok());
    assert!(check_link_parts(&[
        P::VERTEX_INPUT_INTERFACE | P::FRAGMENT_OUTPUT_INTERFACE,
        P::PRE_RASTERIZATION_SHADERS | P::FRAGMENT_SHADER,
    ])
    .is_ok());
    assert!(matches!(
        check_link_parts(&split[..3]),
        Err(PipelineError::Invalid(_))
    ));
    assert!(matches!(
        check_link_parts(&[split[0], split[1], split[2], split[3], split[2]]),
        Err(PipelineError::Invalid(_))
    ));
}
