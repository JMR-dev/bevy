//! Which pipeline stages can make each memory access, by Vulkan's table of
//! supported access types.

use ash::vk::AccessFlags2 as A;
use ash::vk::PipelineStageFlags2 as S;

/// The stages that run shaders.
const SHADERS: S = any_of(&[
    PRE_RASTERIZATION,
    S::FRAGMENT_SHADER,
    S::COMPUTE_SHADER,
    S::RAY_TRACING_SHADER_KHR,
    S::SUBPASS_SHADER_HUAWEI,
]);

/// What `PRE_RASTERIZATION_SHADERS` stands for.
const PRE_RASTERIZATION: S = any_of(&[
    S::VERTEX_SHADER,
    S::TESSELLATION_CONTROL_SHADER,
    S::TESSELLATION_EVALUATION_SHADER,
    S::GEOMETRY_SHADER,
    S::TASK_SHADER_EXT,
    S::MESH_SHADER_EXT,
    S::CLUSTER_CULLING_SHADER_HUAWEI,
]);

/// What `VERTEX_INPUT` stands for.
const VERTEX_INPUT: S = any_of(&[S::INDEX_INPUT, S::VERTEX_ATTRIBUTE_INPUT]);

/// What `ALL_TRANSFER` stands for.
const TRANSFER: S = any_of(&[
    S::COPY,
    S::BLIT,
    S::RESOLVE,
    S::CLEAR,
    S::ACCELERATION_STRUCTURE_COPY_KHR,
]);

/// The stages that work on a framebuffer's pixels.
pub(crate) const FRAMEBUFFER_SPACE: S = any_of(&[
    S::FRAGMENT_SHADER,
    S::EARLY_FRAGMENT_TESTS,
    S::LATE_FRAGMENT_TESTS,
    S::COLOR_ATTACHMENT_OUTPUT,
]);

/// What `ALL_GRAPHICS` stands for.
const GRAPHICS: S = any_of(&[
    S::DRAW_INDIRECT,
    S::CONDITIONAL_RENDERING_EXT,
    VERTEX_INPUT,
    PRE_RASTERIZATION,
    S::TRANSFORM_FEEDBACK_EXT,
    S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
    S::FRAGMENT_DENSITY_PROCESS_EXT,
    FRAMEBUFFER_SPACE,
]);

/// The stages whose accesses `ALL_COMMANDS` covers. Accesses by the host,
/// video coding, optical flow and invocation masks, and those to micromaps,
/// need their own stage named. Structure builds are left out because they
/// read micromaps; the stages here make every other access builds do.
const COMMANDS: S = any_of(&[GRAPHICS, SHADERS, TRANSFER, S::COMMAND_PREPROCESS_NV]);

/// The stages that name several, each with those it stands for.
const GROUPS: [(S, S); 5] = [
    (S::VERTEX_INPUT, VERTEX_INPUT),
    (S::PRE_RASTERIZATION_SHADERS, PRE_RASTERIZATION),
    (S::ALL_TRANSFER, TRANSFER),
    (S::ALL_GRAPHICS, GRAPHICS),
    (S::ALL_COMMANDS, COMMANDS),
];

/// Accesses, each with the stages that make it, any of which is enough.
const SUPPORT: &[(A, S)] = &[
    (
        A::INDIRECT_COMMAND_READ,
        any_of(&[S::DRAW_INDIRECT, S::ACCELERATION_STRUCTURE_BUILD_KHR]),
    ),
    (A::INDEX_READ, S::INDEX_INPUT),
    (A::VERTEX_ATTRIBUTE_READ, S::VERTEX_ATTRIBUTE_INPUT),
    (
        A::INPUT_ATTACHMENT_READ,
        any_of(&[S::FRAGMENT_SHADER, S::SUBPASS_SHADER_HUAWEI]),
    ),
    (A::UNIFORM_READ, SHADERS),
    (A::SHADER_SAMPLED_READ, SHADERS),
    (A::SHADER_STORAGE_READ, SHADERS),
    (A::SHADER_STORAGE_WRITE, SHADERS),
    (
        A::SHADER_READ,
        any_of(&[
            SHADERS,
            S::ACCELERATION_STRUCTURE_BUILD_KHR,
            S::MICROMAP_BUILD_EXT,
        ]),
    ),
    (A::SHADER_WRITE, SHADERS),
    (A::DESCRIPTOR_BUFFER_READ_EXT, SHADERS),
    (A::SHADER_BINDING_TABLE_READ_KHR, S::RAY_TRACING_SHADER_KHR),
    (A::COLOR_ATTACHMENT_READ, S::COLOR_ATTACHMENT_OUTPUT),
    (A::COLOR_ATTACHMENT_WRITE, S::COLOR_ATTACHMENT_OUTPUT),
    (
        A::COLOR_ATTACHMENT_READ_NONCOHERENT_EXT,
        S::COLOR_ATTACHMENT_OUTPUT,
    ),
    (
        A::DEPTH_STENCIL_ATTACHMENT_READ,
        any_of(&[S::EARLY_FRAGMENT_TESTS, S::LATE_FRAGMENT_TESTS]),
    ),
    (
        A::DEPTH_STENCIL_ATTACHMENT_WRITE,
        any_of(&[S::EARLY_FRAGMENT_TESTS, S::LATE_FRAGMENT_TESTS]),
    ),
    // Vulkan's table leaves micromap builds out of both transfer accesses,
    // but its micromap serialization commands ask for them.
    (
        A::TRANSFER_READ,
        any_of(&[
            S::COPY,
            S::BLIT,
            S::RESOLVE,
            S::ACCELERATION_STRUCTURE_BUILD_KHR,
            S::ACCELERATION_STRUCTURE_COPY_KHR,
            S::MICROMAP_BUILD_EXT,
        ]),
    ),
    (
        A::TRANSFER_WRITE,
        any_of(&[
            TRANSFER,
            S::ACCELERATION_STRUCTURE_BUILD_KHR,
            S::MICROMAP_BUILD_EXT,
        ]),
    ),
    (A::HOST_READ, S::HOST),
    (A::HOST_WRITE, S::HOST),
    (
        A::CONDITIONAL_RENDERING_READ_EXT,
        S::CONDITIONAL_RENDERING_EXT,
    ),
    (
        A::FRAGMENT_DENSITY_MAP_READ_EXT,
        S::FRAGMENT_DENSITY_PROCESS_EXT,
    ),
    (
        A::FRAGMENT_SHADING_RATE_ATTACHMENT_READ_KHR,
        S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
    ),
    (A::INVOCATION_MASK_READ_HUAWEI, S::INVOCATION_MASK_HUAWEI),
    (A::TRANSFORM_FEEDBACK_WRITE_EXT, S::TRANSFORM_FEEDBACK_EXT),
    (
        A::TRANSFORM_FEEDBACK_COUNTER_READ_EXT,
        any_of(&[S::DRAW_INDIRECT, S::TRANSFORM_FEEDBACK_EXT]),
    ),
    (
        A::TRANSFORM_FEEDBACK_COUNTER_WRITE_EXT,
        S::TRANSFORM_FEEDBACK_EXT,
    ),
    (A::COMMAND_PREPROCESS_READ_NV, S::COMMAND_PREPROCESS_NV),
    (A::COMMAND_PREPROCESS_WRITE_NV, S::COMMAND_PREPROCESS_NV),
    (
        A::ACCELERATION_STRUCTURE_READ_KHR,
        any_of(&[
            S::RAY_TRACING_SHADER_KHR,
            S::ACCELERATION_STRUCTURE_BUILD_KHR,
            S::ACCELERATION_STRUCTURE_COPY_KHR,
        ]),
    ),
    (
        A::ACCELERATION_STRUCTURE_WRITE_KHR,
        any_of(&[
            S::ACCELERATION_STRUCTURE_BUILD_KHR,
            S::ACCELERATION_STRUCTURE_COPY_KHR,
        ]),
    ),
    (
        A::MICROMAP_READ_EXT,
        any_of(&[S::MICROMAP_BUILD_EXT, S::ACCELERATION_STRUCTURE_BUILD_KHR]),
    ),
    (A::MICROMAP_WRITE_EXT, S::MICROMAP_BUILD_EXT),
    (A::VIDEO_DECODE_READ_KHR, S::VIDEO_DECODE_KHR),
    (A::VIDEO_DECODE_WRITE_KHR, S::VIDEO_DECODE_KHR),
    (A::VIDEO_ENCODE_READ_KHR, S::VIDEO_ENCODE_KHR),
    (A::VIDEO_ENCODE_WRITE_KHR, S::VIDEO_ENCODE_KHR),
    (A::OPTICAL_FLOW_READ_NV, S::OPTICAL_FLOW_NV),
    (A::OPTICAL_FLOW_WRITE_NV, S::OPTICAL_FLOW_NV),
];

/// All of `stages` together.
const fn any_of(stages: &[S]) -> S {
    let mut all = 0;
    let mut index = 0;
    while index < stages.len() {
        all |= stages[index].as_raw();
        index += 1;
    }
    S::from_raw(all)
}

/// `stages`, with the stages that name several replaced by those they stand
/// for.
pub(crate) fn each_stage(stages: S) -> S {
    GROUPS
        .iter()
        .filter(|(group, _)| stages.contains(*group))
        .fold(stages, |all, &(group, members)| (all & !group) | members)
}

/// Whether a graphics pipeline runs every one of `stages`, named one by one
/// or together.
pub(crate) fn all_graphics(stages: S) -> bool {
    let ends = S::TOP_OF_PIPE | S::BOTTOM_OF_PIPE;
    (GRAPHICS | ends).contains(each_stage(stages))
}

/// Those of `accesses` that none of `stages` makes. Shaders other than ray
/// tracing's read acceleration structures only with `ray_query`.
pub(crate) fn unsupported_accesses(stages: S, accesses: A, ray_query: bool) -> A {
    let stages = each_stage(stages);
    let any_stage = A::MEMORY_READ | A::MEMORY_WRITE;
    let queries = if ray_query && stages.intersects(SHADERS) {
        A::ACCELERATION_STRUCTURE_READ_KHR
    } else {
        A::NONE
    };
    let supported = SUPPORT
        .iter()
        .filter(|(_, makers)| stages.intersects(*makers))
        .fold(any_stage | queries, |all, (access, _)| all | *access);
    accesses & !supported
}
