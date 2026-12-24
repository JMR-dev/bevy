//! Unit test for what every access means to Vulkan. The masks come from
//! the specification: its table of the access types each pipeline stage
//! supports, and the synchronization each command's description asks for.

use ash::vk::AccessFlags2 as A;
use ash::vk::PipelineStageFlags2 as S;

use super::{Access, Shader};

const TESTS: S = S::from_raw(S::EARLY_FRAGMENT_TESTS.as_raw() | S::LATE_FRAGMENT_TESTS.as_raw());
const BUILD: S = S::ACCELERATION_STRUCTURE_BUILD_KHR;
const MICROMAPS: S = S::MICROMAP_BUILD_EXT;

/// Every access outside shaders the caller names, with the stages and
/// accesses it stands for.
pub(super) const FIXED: [(Access, S, &[A]); 41] = [
    (
        Access::IndirectBuffer,
        S::DRAW_INDIRECT,
        &[A::INDIRECT_COMMAND_READ],
    ),
    (
        Access::ConditionalRenderingRead,
        S::CONDITIONAL_RENDERING_EXT,
        &[A::CONDITIONAL_RENDERING_READ_EXT],
    ),
    (
        Access::TransformFeedbackWrite,
        S::TRANSFORM_FEEDBACK_EXT,
        &[A::TRANSFORM_FEEDBACK_WRITE_EXT],
    ),
    (
        Access::TransformFeedbackCounterWrite,
        S::TRANSFORM_FEEDBACK_EXT,
        &[A::TRANSFORM_FEEDBACK_COUNTER_WRITE_EXT],
    ),
    (
        Access::TransformFeedbackCounterRead,
        S::from_raw(S::DRAW_INDIRECT.as_raw() | S::TRANSFORM_FEEDBACK_EXT.as_raw()),
        &[A::TRANSFORM_FEEDBACK_COUNTER_READ_EXT],
    ),
    (Access::IndexBuffer, S::INDEX_INPUT, &[A::INDEX_READ]),
    (
        Access::VertexBuffer,
        S::VERTEX_ATTRIBUTE_INPUT,
        &[A::VERTEX_ATTRIBUTE_READ],
    ),
    (
        Access::ColorAttachmentRead,
        S::COLOR_ATTACHMENT_OUTPUT,
        &[A::COLOR_ATTACHMENT_READ],
    ),
    (
        Access::ColorAttachmentWrite,
        S::COLOR_ATTACHMENT_OUTPUT,
        &[A::COLOR_ATTACHMENT_READ, A::COLOR_ATTACHMENT_WRITE],
    ),
    (
        Access::DepthStencilAttachmentRead,
        TESTS,
        &[A::DEPTH_STENCIL_ATTACHMENT_READ],
    ),
    (
        Access::DepthStencilAttachmentWrite,
        TESTS,
        &[
            A::DEPTH_STENCIL_ATTACHMENT_READ,
            A::DEPTH_STENCIL_ATTACHMENT_WRITE,
        ],
    ),
    (Access::TransferRead, S::ALL_TRANSFER, &[A::TRANSFER_READ]),
    (Access::TransferWrite, S::ALL_TRANSFER, &[A::TRANSFER_WRITE]),
    (Access::HostRead, S::HOST, &[A::HOST_READ]),
    (Access::HostWrite, S::HOST, &[A::HOST_WRITE]),
    (Access::Present, S::NONE, &[]),
    (Access::Acquired(S::CLEAR), S::CLEAR, &[]),
    (
        Access::General,
        S::ALL_COMMANDS,
        &[A::MEMORY_READ, A::MEMORY_WRITE],
    ),
    (Access::AccelerationStructureInput, BUILD, &[A::SHADER_READ]),
    (
        Access::AccelerationStructureRead,
        BUILD,
        &[A::ACCELERATION_STRUCTURE_READ_KHR],
    ),
    (
        Access::AccelerationStructureWrite,
        BUILD,
        &[
            A::ACCELERATION_STRUCTURE_READ_KHR,
            A::ACCELERATION_STRUCTURE_WRITE_KHR,
        ],
    ),
    (
        Access::AccelerationStructureSerialRead,
        BUILD,
        &[A::TRANSFER_READ],
    ),
    (
        Access::AccelerationStructureSerialWrite,
        BUILD,
        &[A::TRANSFER_WRITE],
    ),
    (
        Access::ShaderBindingTableRead,
        S::RAY_TRACING_SHADER_KHR,
        &[A::SHADER_READ],
    ),
    (Access::MicromapInput, MICROMAPS, &[A::SHADER_READ]),
    (Access::MicromapRead, MICROMAPS, &[A::MICROMAP_READ_EXT]),
    (
        Access::MicromapWrite,
        MICROMAPS,
        &[A::MICROMAP_READ_EXT, A::MICROMAP_WRITE_EXT],
    ),
    (Access::MicromapAttached, BUILD, &[A::MICROMAP_READ_EXT]),
    (Access::MicromapSerialRead, MICROMAPS, &[A::TRANSFER_READ]),
    (Access::MicromapSerialWrite, MICROMAPS, &[A::TRANSFER_WRITE]),
    (
        Access::FragmentShadingRateAttachment,
        S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
        &[A::FRAGMENT_SHADING_RATE_ATTACHMENT_READ_KHR],
    ),
    (
        Access::CommandPreprocessRead,
        S::COMMAND_PREPROCESS_NV,
        &[A::COMMAND_PREPROCESS_READ_NV],
    ),
    (
        Access::CommandPreprocessWrite,
        S::COMMAND_PREPROCESS_NV,
        &[A::COMMAND_PREPROCESS_WRITE_NV],
    ),
    (
        Access::OpticalFlowRead,
        S::OPTICAL_FLOW_NV,
        &[A::OPTICAL_FLOW_READ_NV],
    ),
    (
        Access::OpticalFlowWrite,
        S::OPTICAL_FLOW_NV,
        &[A::OPTICAL_FLOW_WRITE_NV],
    ),
    (
        Access::VideoDecodeDpb,
        S::VIDEO_DECODE_KHR,
        &[A::VIDEO_DECODE_READ_KHR, A::VIDEO_DECODE_WRITE_KHR],
    ),
    (
        Access::VideoDecodeDst,
        S::VIDEO_DECODE_KHR,
        &[A::VIDEO_DECODE_WRITE_KHR],
    ),
    (
        Access::VideoDecodeBitstream,
        S::VIDEO_DECODE_KHR,
        &[A::VIDEO_DECODE_READ_KHR],
    ),
    (
        Access::VideoEncodeDpb,
        S::VIDEO_ENCODE_KHR,
        &[A::VIDEO_ENCODE_READ_KHR, A::VIDEO_ENCODE_WRITE_KHR],
    ),
    (
        Access::VideoEncodeSrc,
        S::VIDEO_ENCODE_KHR,
        &[A::VIDEO_ENCODE_READ_KHR],
    ),
    (
        Access::VideoEncodeBitstream,
        S::VIDEO_ENCODE_KHR,
        &[A::VIDEO_ENCODE_WRITE_KHR],
    ),
];

/// The accesses that happen in shaders the caller names.
pub(super) const IN_SHADERS: [(fn(Shader) -> Access, A); 5] = [
    (Access::UniformRead, A::UNIFORM_READ),
    (Access::ShaderSampledRead, A::SHADER_SAMPLED_READ),
    (Access::ShaderStorageRead, A::SHADER_STORAGE_READ),
    (Access::ShaderStorageWrite, A::SHADER_STORAGE_WRITE),
    (
        Access::AccelerationStructureTrace,
        A::ACCELERATION_STRUCTURE_READ_KHR,
    ),
];

pub(super) const SHADERS: [(Shader, S); 7] = [
    (Shader::Vertex, S::VERTEX_SHADER),
    (Shader::Fragment, S::FRAGMENT_SHADER),
    (Shader::Compute, S::COMPUTE_SHADER),
    (Shader::RayTracing, S::RAY_TRACING_SHADER_KHR),
    (Shader::Task, S::TASK_SHADER_EXT),
    (Shader::Mesh, S::MESH_SHADER_EXT),
    (Shader::Any, S::ALL_COMMANDS),
];

/// Every write access the tables name.
const WRITES: [A; 14] = [
    A::TRANSFORM_FEEDBACK_WRITE_EXT,
    A::TRANSFORM_FEEDBACK_COUNTER_WRITE_EXT,
    A::SHADER_STORAGE_WRITE,
    A::COLOR_ATTACHMENT_WRITE,
    A::DEPTH_STENCIL_ATTACHMENT_WRITE,
    A::TRANSFER_WRITE,
    A::HOST_WRITE,
    A::MEMORY_WRITE,
    A::ACCELERATION_STRUCTURE_WRITE_KHR,
    A::MICROMAP_WRITE_EXT,
    A::COMMAND_PREPROCESS_WRITE_NV,
    A::OPTICAL_FLOW_WRITE_NV,
    A::VIDEO_DECODE_WRITE_KHR,
    A::VIDEO_ENCODE_WRITE_KHR,
];

/// Checks `access` stands for exactly `stage` and `accesses`, and writes
/// when one of them does.
fn check(access: Access, stage: S, accesses: &[A]) {
    let info = access.info();
    let mask = accesses.iter().fold(A::NONE, |all, &one| all | one);
    let writes = accesses.iter().any(|one| WRITES.contains(one));
    assert_eq!(
        (info.stage, info.access, info.writes),
        (stage, mask, writes),
        "{access:?}"
    );
}

#[test]
fn every_access_has_the_specified_stages_and_accesses() {
    for (access, stage, accesses) in FIXED {
        check(access, stage, accesses);
    }
    for (in_shader, access) in IN_SHADERS {
        for (shader, stage) in SHADERS {
            check(in_shader(shader), stage, &[access]);
        }
    }
}
