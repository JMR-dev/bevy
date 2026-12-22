//! The ways a resource can be used, each with the stage, access mask
//! and image layout it means to Vulkan.

use ash::vk;

/// The shader stages an access happens in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shader {
    /// The vertex shader.
    Vertex,
    /// The fragment shader.
    Fragment,
    /// A compute shader.
    Compute,
    /// Any ray tracing shader: ray generation, hits, misses, intersections
    /// and callables.
    RayTracing,
    /// A task shader.
    Task,
    /// A mesh shader.
    Mesh,
    /// Any stage; the coarsest and slowest choice.
    Any,
}

impl Shader {
    fn stage(self) -> vk::PipelineStageFlags2 {
        match self {
            Self::Vertex => vk::PipelineStageFlags2::VERTEX_SHADER,
            Self::Fragment => vk::PipelineStageFlags2::FRAGMENT_SHADER,
            Self::Compute => vk::PipelineStageFlags2::COMPUTE_SHADER,
            Self::RayTracing => vk::PipelineStageFlags2::RAY_TRACING_SHADER_KHR,
            Self::Task => vk::PipelineStageFlags2::TASK_SHADER_EXT,
            Self::Mesh => vk::PipelineStageFlags2::MESH_SHADER_EXT,
            Self::Any => vk::PipelineStageFlags2::ALL_COMMANDS,
        }
    }
}

/// One way the GPU or host uses a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read as indirect draw or dispatch arguments.
    IndirectBuffer,
    /// Read as a conditional rendering predicate; needs
    /// `conditionalRendering`.
    ConditionalRenderingRead,
    /// Written by transform feedback; needs `transformFeedback`.
    TransformFeedbackWrite,
    /// A transform feedback counter written when capture ends.
    TransformFeedbackCounterWrite,
    /// A transform feedback counter read to resume capture, or by a
    /// byte-count draw.
    TransformFeedbackCounterRead,
    /// Read as an index buffer.
    IndexBuffer,
    /// Read as a vertex buffer.
    VertexBuffer,
    /// Read as a uniform buffer.
    UniformRead(Shader),
    /// Sampled as a texture or read as a uniform texel buffer.
    ShaderSampledRead(Shader),
    /// Read as a storage buffer or image.
    ShaderStorageRead(Shader),
    /// Written as a storage buffer or image.
    ShaderStorageWrite(Shader),
    /// Read as a color attachment, as by blending.
    ColorAttachmentRead,
    /// Written as a color attachment, and read by loading or blending.
    ColorAttachmentWrite,
    /// Read as a depth/stencil attachment by depth or stencil tests.
    DepthStencilAttachmentRead,
    /// Tested and written as a depth/stencil attachment.
    DepthStencilAttachmentWrite,
    /// The source of a copy, blit or resolve.
    TransferRead,
    /// The destination of a copy, blit, clear, fill or update.
    TransferWrite,
    /// Read by the host through a mapping.
    HostRead,
    /// Written by the host through a mapping.
    HostWrite,
    /// Handed to the presentation engine. This only ends a barrier: one
    /// that starts from it wouldn't wait for the image's acquire, so the
    /// first barrier afterwards starts from [`Access::Acquired`].
    Present,
    /// Just acquired from a swapchain, in a submission that waits on the
    /// acquire's semaphore at these stages. A barrier that starts from
    /// this follows the wait, so it can't change the image while the
    /// presentation engine still reads it.
    Acquired(vk::PipelineStageFlags2),
    /// Any read or write by any stage; the coarsest and slowest choice.
    General,
    /// An acceleration structure build reading its vertices, indices,
    /// transforms, boxes or instances.
    AccelerationStructureInput,
    /// A build, copy or property query reading a structure.
    AccelerationStructureRead,
    /// A build or copy writing a structure or its scratch memory.
    AccelerationStructureWrite,
    /// A shader tracing rays through a structure.
    AccelerationStructureTrace(Shader),
    /// Deserializing a structure from memory.
    AccelerationStructureSerialRead,
    /// Serializing a structure into memory.
    AccelerationStructureSerialWrite,
    /// A trace reading its shader binding table.
    ShaderBindingTableRead,
    /// A micromap build reading its opacity data or triangle array.
    MicromapInput,
    /// A copy or property query reading a micromap.
    MicromapRead,
    /// A build or copy writing a micromap or its scratch memory.
    MicromapWrite,
    /// An acceleration structure build reading a micromap attached to its
    /// triangles.
    MicromapAttached,
    /// Deserializing a micromap from memory.
    MicromapSerialRead,
    /// Serializing a micromap into memory.
    MicromapSerialWrite,
    /// Rendering reading a fragment shading rate attachment.
    FragmentShadingRateAttachment,
    /// Preprocessing generated commands reading their input streams,
    /// sequence count and sequence indices.
    CommandPreprocessRead,
    /// Preprocessing generated commands writing the preprocess buffer,
    /// which execution reads as [`Access::IndirectBuffer`].
    CommandPreprocessWrite,
    /// Optical flow reading its input, reference and hint images.
    OpticalFlowRead,
    /// Optical flow writing its flow vector and cost images.
    OpticalFlowWrite,
    /// Video decoding reading and writing DPB pictures.
    VideoDecodeDpb,
    /// Video encoding reading and writing DPB pictures.
    VideoEncodeDpb,
    /// Video encoding reading its source picture.
    VideoEncodeSrc,
    /// Video encoding writing its bitstream buffer.
    VideoEncodeBitstream,
    /// Video decoding writing its output picture.
    VideoDecodeDst,
    /// Video decoding reading its bitstream buffer.
    VideoDecodeBitstream,
}

/// What an [`Access`] means to Vulkan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessInfo {
    /// Pipeline stages the access happens in.
    pub stage: vk::PipelineStageFlags2,
    /// Memory accesses it performs.
    pub access: vk::AccessFlags2,
    /// Image layout it needs; `GENERAL` for buffer-only accesses.
    pub layout: vk::ImageLayout,
    /// Whether it writes.
    pub writes: bool,
}

impl Access {
    /// The stages, accesses and layout this access stands for.
    pub fn info(self) -> AccessInfo {
        use vk::AccessFlags2 as A;
        use vk::ImageLayout as L;
        use vk::PipelineStageFlags2 as S;
        let tests = S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
        let (stage, access, layout, writes) = match self {
            Self::IndirectBuffer => (
                S::DRAW_INDIRECT,
                A::INDIRECT_COMMAND_READ,
                L::GENERAL,
                false,
            ),
            Self::ConditionalRenderingRead => (
                S::CONDITIONAL_RENDERING_EXT,
                A::CONDITIONAL_RENDERING_READ_EXT,
                L::GENERAL,
                false,
            ),
            Self::TransformFeedbackWrite => (
                S::TRANSFORM_FEEDBACK_EXT,
                A::TRANSFORM_FEEDBACK_WRITE_EXT,
                L::GENERAL,
                true,
            ),
            Self::TransformFeedbackCounterWrite => (
                S::TRANSFORM_FEEDBACK_EXT,
                A::TRANSFORM_FEEDBACK_COUNTER_WRITE_EXT,
                L::GENERAL,
                true,
            ),
            Self::TransformFeedbackCounterRead => (
                S::TRANSFORM_FEEDBACK_EXT | S::DRAW_INDIRECT,
                A::TRANSFORM_FEEDBACK_COUNTER_READ_EXT,
                L::GENERAL,
                false,
            ),
            Self::IndexBuffer => (S::INDEX_INPUT, A::INDEX_READ, L::GENERAL, false),
            Self::VertexBuffer => (
                S::VERTEX_ATTRIBUTE_INPUT,
                A::VERTEX_ATTRIBUTE_READ,
                L::GENERAL,
                false,
            ),
            Self::UniformRead(shader) => (shader.stage(), A::UNIFORM_READ, L::GENERAL, false),
            Self::ShaderSampledRead(shader) => (
                shader.stage(),
                A::SHADER_SAMPLED_READ,
                L::SHADER_READ_ONLY_OPTIMAL,
                false,
            ),
            Self::ShaderStorageRead(shader) => {
                (shader.stage(), A::SHADER_STORAGE_READ, L::GENERAL, false)
            }
            Self::ShaderStorageWrite(shader) => {
                (shader.stage(), A::SHADER_STORAGE_WRITE, L::GENERAL, true)
            }
            Self::ColorAttachmentRead => (
                S::COLOR_ATTACHMENT_OUTPUT,
                A::COLOR_ATTACHMENT_READ,
                L::COLOR_ATTACHMENT_OPTIMAL,
                false,
            ),
            Self::ColorAttachmentWrite => (
                S::COLOR_ATTACHMENT_OUTPUT,
                A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE,
                L::COLOR_ATTACHMENT_OPTIMAL,
                true,
            ),
            Self::DepthStencilAttachmentRead => (
                tests,
                A::DEPTH_STENCIL_ATTACHMENT_READ,
                L::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
                false,
            ),
            Self::DepthStencilAttachmentWrite => (
                tests,
                A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE,
                L::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
                true,
            ),
            Self::TransferRead => (
                S::ALL_TRANSFER,
                A::TRANSFER_READ,
                L::TRANSFER_SRC_OPTIMAL,
                false,
            ),
            Self::TransferWrite => (
                S::ALL_TRANSFER,
                A::TRANSFER_WRITE,
                L::TRANSFER_DST_OPTIMAL,
                true,
            ),
            Self::HostRead => (S::HOST, A::HOST_READ, L::GENERAL, false),
            Self::HostWrite => (S::HOST, A::HOST_WRITE, L::GENERAL, true),
            Self::Present => (S::NONE, A::NONE, L::PRESENT_SRC_KHR, false),
            Self::Acquired(wait) => (wait, A::NONE, L::PRESENT_SRC_KHR, false),
            Self::General => (
                S::ALL_COMMANDS,
                A::MEMORY_READ | A::MEMORY_WRITE,
                L::GENERAL,
                true,
            ),
            Self::AccelerationStructureInput => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::SHADER_READ,
                L::GENERAL,
                false,
            ),
            Self::AccelerationStructureRead => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::ACCELERATION_STRUCTURE_READ_KHR,
                L::GENERAL,
                false,
            ),
            // Scratch memory is read as well as written, so a later build
            // reusing it waits for both.
            Self::AccelerationStructureWrite => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::ACCELERATION_STRUCTURE_READ_KHR | A::ACCELERATION_STRUCTURE_WRITE_KHR,
                L::GENERAL,
                true,
            ),
            Self::AccelerationStructureTrace(shader) => (
                shader.stage(),
                A::ACCELERATION_STRUCTURE_READ_KHR,
                L::GENERAL,
                false,
            ),
            Self::AccelerationStructureSerialRead => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::TRANSFER_READ,
                L::GENERAL,
                false,
            ),
            Self::AccelerationStructureSerialWrite => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::TRANSFER_WRITE,
                L::GENERAL,
                true,
            ),
            // Shader reads include binding table reads, which need no
            // extra extension.
            Self::ShaderBindingTableRead => {
                (S::RAY_TRACING_SHADER_KHR, A::SHADER_READ, L::GENERAL, false)
            }
            Self::MicromapInput => (S::MICROMAP_BUILD_EXT, A::SHADER_READ, L::GENERAL, false),
            Self::MicromapRead => (
                S::MICROMAP_BUILD_EXT,
                A::MICROMAP_READ_EXT,
                L::GENERAL,
                false,
            ),
            // Scratch memory is read as well as written, as for structures.
            Self::MicromapWrite => (
                S::MICROMAP_BUILD_EXT,
                A::MICROMAP_READ_EXT | A::MICROMAP_WRITE_EXT,
                L::GENERAL,
                true,
            ),
            Self::MicromapAttached => (
                S::ACCELERATION_STRUCTURE_BUILD_KHR,
                A::MICROMAP_READ_EXT,
                L::GENERAL,
                false,
            ),
            Self::MicromapSerialRead => {
                (S::MICROMAP_BUILD_EXT, A::TRANSFER_READ, L::GENERAL, false)
            }
            Self::MicromapSerialWrite => {
                (S::MICROMAP_BUILD_EXT, A::TRANSFER_WRITE, L::GENERAL, true)
            }
            Self::FragmentShadingRateAttachment => (
                S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
                A::FRAGMENT_SHADING_RATE_ATTACHMENT_READ_KHR,
                L::FRAGMENT_SHADING_RATE_ATTACHMENT_OPTIMAL_KHR,
                false,
            ),
            Self::CommandPreprocessRead => (
                S::COMMAND_PREPROCESS_NV,
                A::COMMAND_PREPROCESS_READ_NV,
                L::GENERAL,
                false,
            ),
            Self::CommandPreprocessWrite => (
                S::COMMAND_PREPROCESS_NV,
                A::COMMAND_PREPROCESS_WRITE_NV,
                L::GENERAL,
                true,
            ),
            Self::OpticalFlowRead => (
                S::OPTICAL_FLOW_NV,
                A::OPTICAL_FLOW_READ_NV,
                L::GENERAL,
                false,
            ),
            Self::OpticalFlowWrite => (
                S::OPTICAL_FLOW_NV,
                A::OPTICAL_FLOW_WRITE_NV,
                L::GENERAL,
                true,
            ),
            Self::VideoDecodeDpb => (
                S::VIDEO_DECODE_KHR,
                A::VIDEO_DECODE_READ_KHR | A::VIDEO_DECODE_WRITE_KHR,
                L::VIDEO_DECODE_DPB_KHR,
                true,
            ),
            Self::VideoEncodeDpb => (
                S::VIDEO_ENCODE_KHR,
                A::VIDEO_ENCODE_READ_KHR | A::VIDEO_ENCODE_WRITE_KHR,
                L::VIDEO_ENCODE_DPB_KHR,
                true,
            ),
            Self::VideoEncodeSrc => (
                S::VIDEO_ENCODE_KHR,
                A::VIDEO_ENCODE_READ_KHR,
                L::VIDEO_ENCODE_SRC_KHR,
                false,
            ),
            Self::VideoEncodeBitstream => (
                S::VIDEO_ENCODE_KHR,
                A::VIDEO_ENCODE_WRITE_KHR,
                L::GENERAL,
                true,
            ),
            Self::VideoDecodeDst => (
                S::VIDEO_DECODE_KHR,
                A::VIDEO_DECODE_WRITE_KHR,
                L::VIDEO_DECODE_DST_KHR,
                true,
            ),
            Self::VideoDecodeBitstream => (
                S::VIDEO_DECODE_KHR,
                A::VIDEO_DECODE_READ_KHR,
                L::GENERAL,
                false,
            ),
        };
        AccessInfo {
            stage,
            access,
            layout,
            writes,
        }
    }
}
