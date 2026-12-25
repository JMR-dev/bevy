//! Unit tests for which stages make which accesses. The cases come from
//! Vulkan's table of supported access types.

use ash::vk::AccessFlags2 as A;
use ash::vk::PipelineStageFlags2 as S;

use super::access_tests::{FIXED, IN_SHADERS, SHADERS};
use super::stages::{all_graphics, each_stage, unsupported_accesses};

#[test]
fn every_access_is_one_its_own_stages_make() {
    let in_shaders = IN_SHADERS.into_iter().flat_map(|(in_shader, _)| {
        SHADERS
            .into_iter()
            .map(move |(shader, _)| in_shader(shader))
    });
    let fixed = FIXED.into_iter().map(|(access, ..)| access);
    for access in fixed.chain(in_shaders) {
        let info = access.info();
        let left = unsupported_accesses(info.stage, info.access, true);
        assert_eq!(left, A::NONE, "{access:?}");
    }
}

#[test]
fn stages_dont_make_the_accesses_of_others() {
    let cases = [
        (S::NONE, A::SHADER_READ),
        (S::VERTEX_SHADER, A::INPUT_ATTACHMENT_READ),
        (S::VERTEX_SHADER, A::COLOR_ATTACHMENT_WRITE),
        (S::FRAGMENT_SHADER, A::DEPTH_STENCIL_ATTACHMENT_WRITE),
        (S::COLOR_ATTACHMENT_OUTPUT, A::SHADER_READ),
        (S::EARLY_FRAGMENT_TESTS, A::COLOR_ATTACHMENT_READ),
        (S::INDEX_INPUT, A::VERTEX_ATTRIBUTE_READ),
        (S::VERTEX_ATTRIBUTE_INPUT, A::INDEX_READ),
        (S::CLEAR, A::TRANSFER_READ),
        (S::COMPUTE_SHADER, A::TRANSFER_WRITE),
        (S::ALL_GRAPHICS, A::TRANSFER_READ),
        (S::ALL_COMMANDS, A::HOST_READ),
        (S::ALL_COMMANDS, A::MICROMAP_READ_EXT),
        (S::ALL_COMMANDS, A::VIDEO_DECODE_READ_KHR),
    ];
    for (stage, access) in cases {
        let left = unsupported_accesses(stage, access, true);
        assert_eq!(left, access, "{stage:?} {access:?}");
    }
    let some = A::SHADER_READ | A::INDEX_READ;
    let left = unsupported_accesses(S::FRAGMENT_SHADER, some, true);
    assert_eq!(left, A::INDEX_READ, "only what isn't made is left");
}

#[test]
fn stages_that_name_several_make_the_accesses_of_each() {
    let cases = [
        (S::VERTEX_INPUT, A::INDEX_READ | A::VERTEX_ATTRIBUTE_READ),
        (S::PRE_RASTERIZATION_SHADERS, A::SHADER_STORAGE_WRITE),
        (S::ALL_TRANSFER, A::TRANSFER_READ | A::TRANSFER_WRITE),
        (
            S::ALL_GRAPHICS,
            A::INDIRECT_COMMAND_READ
                | A::INDEX_READ
                | A::UNIFORM_READ
                | A::INPUT_ATTACHMENT_READ
                | A::COLOR_ATTACHMENT_WRITE
                | A::DEPTH_STENCIL_ATTACHMENT_READ,
        ),
        (
            S::ALL_COMMANDS,
            A::SHADER_READ
                | A::TRANSFER_WRITE
                | A::COLOR_ATTACHMENT_READ
                | A::ACCELERATION_STRUCTURE_WRITE_KHR,
        ),
    ];
    for (stage, accesses) in cases {
        let left = unsupported_accesses(stage, accesses, false);
        assert_eq!(left, A::NONE, "{stage:?}");
    }
}

#[test]
fn shaders_read_structures_only_with_ray_queries() {
    let read = A::ACCELERATION_STRUCTURE_READ_KHR;
    for shader in [S::FRAGMENT_SHADER, S::COMPUTE_SHADER] {
        assert_eq!(unsupported_accesses(shader, read, false), read);
        assert_eq!(unsupported_accesses(shader, read, true), A::NONE);
    }
    let tracing = S::RAY_TRACING_SHADER_KHR;
    assert_eq!(unsupported_accesses(tracing, read, false), A::NONE);
    let output = S::COLOR_ATTACHMENT_OUTPUT;
    assert_eq!(unsupported_accesses(output, read, true), read);
}

#[test]
fn graphics_stages_are_told_from_others() {
    let graphics = [
        S::NONE,
        S::TOP_OF_PIPE,
        S::BOTTOM_OF_PIPE,
        S::DRAW_INDIRECT,
        S::VERTEX_INPUT,
        S::PRE_RASTERIZATION_SHADERS,
        S::MESH_SHADER_EXT,
        S::FRAGMENT_SHADER | S::COLOR_ATTACHMENT_OUTPUT,
        S::ALL_GRAPHICS,
    ];
    for stages in graphics {
        assert!(all_graphics(stages), "{stages:?}");
    }
    let others = [
        S::COMPUTE_SHADER,
        S::ALL_TRANSFER,
        S::HOST,
        S::RAY_TRACING_SHADER_KHR,
        S::ALL_GRAPHICS | S::COPY,
        S::ALL_COMMANDS,
    ];
    for stages in others {
        assert!(!all_graphics(stages), "{stages:?}");
    }
}

#[test]
fn stages_that_name_several_are_replaced_by_each() {
    assert_eq!(each_stage(S::FRAGMENT_SHADER), S::FRAGMENT_SHADER);
    assert_eq!(
        each_stage(S::VERTEX_INPUT | S::HOST),
        S::INDEX_INPUT | S::VERTEX_ATTRIBUTE_INPUT | S::HOST
    );
}
