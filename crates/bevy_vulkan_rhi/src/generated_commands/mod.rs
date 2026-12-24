//! NVIDIA's device-generated commands (`VK_NV_device_generated_commands`
//! and its compute extension): layouts describing sequences of state
//! changes and one draw or dispatch each, which the GPU reads from buffers
//! and turns into commands.

#[cfg(test)]
#[expect(unsafe_code, reason = "records generated binds in device tests")]
mod bind_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records generated dispatches in device tests")]
mod compute_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records generated commands in device tests")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records grouped draws in device tests")]
mod group_device_tests;
#[expect(unsafe_code, reason = "builds layouts and queries their memory")]
mod layout;
#[cfg(test)]
mod layout_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records generated mesh draws in device tests")]
mod mesh_device_tests;
#[cfg(test)]
mod pipeline_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod refusal_device_tests;
mod rules;
#[cfg(test)]
mod rules_tests;

use alloc::sync::Arc;

use ash::vk;

pub use self::layout::IndirectCommandsLayout;
pub(crate) use self::layout::{generated_fns, has_shader_groups};
use crate::buffer::Buffer;
use crate::descriptor::PipelineLayout;
use crate::pipeline::Pipeline;

/// What a token reads from its stream for each sequence.
#[derive(Clone, Copy, Debug)]
pub enum TokenKind<'a> {
    /// A `VkBindShaderGroupIndirectCommandNV`: which of the bound graphics
    /// pipeline's shader groups draws.
    ShaderGroup,
    /// A `VkSetStateFlagsIndirectCommandNV` setting the named state.
    StateFlags(vk::IndirectStateFlagsNV),
    /// A `VkBindIndexBufferIndirectCommandNV`, its index types optionally
    /// given as other APIs' values.
    IndexBuffer {
        /// Vulkan index types the input may name by another value.
        index_types: &'a [vk::IndexType],
        /// The value standing for each, as long as `index_types`.
        values: &'a [u32],
    },
    /// A `VkBindVertexBufferIndirectCommandNV` for one binding.
    VertexBuffer {
        /// The binding it fills.
        binding: u32,
        /// Whether the input's stride replaces the pipeline's.
        dynamic_stride: bool,
    },
    /// `size` bytes of push constants at `offset` for `stages`.
    PushConstant {
        /// The layout whose ranges hold the push, which the generated
        /// commands' pipeline is made with.
        layout: &'a Arc<PipelineLayout>,
        /// The stages pushed to.
        stages: vk::ShaderStageFlags,
        /// Where the push starts in the ranges.
        offset: u32,
        /// How many bytes it pushes.
        size: u32,
    },
    /// A `VkDrawIndexedIndirectCommand`.
    DrawIndexed,
    /// A `VkDrawIndirectCommand`.
    Draw,
    /// A `VkDrawMeshTasksIndirectCommandNV`, for pipelines whose mesh
    /// shader is written for `VK_NV_mesh_shader`.
    DrawTasks,
    /// A `VkDrawMeshTasksIndirectCommandEXT`, for pipelines whose mesh
    /// shader is written for `VK_EXT_mesh_shader`.
    DrawMeshTasks,
    /// A `VkBindPipelineIndirectCommandNV`: a compute pipeline's indirect
    /// address.
    Pipeline,
    /// A `VkDispatchIndirectCommand`.
    Dispatch,
}

/// One token: its input, and where that sits in each sequence.
#[derive(Clone, Copy, Debug)]
pub struct Token<'a> {
    /// What it reads and does.
    pub kind: TokenKind<'a>,
    /// The stream holding its input.
    pub stream: u32,
    /// The input's offset in the stream's sequence stride.
    pub offset: u32,
}

/// One preprocessing or execution of generated commands: the layout, its
/// pipeline, the streams of inputs, and the memory the driver builds the
/// commands in.
#[derive(Clone, Copy, Debug)]
pub struct GeneratedCommands<'a> {
    /// The layout of each sequence.
    pub layout: &'a Arc<IndirectCommandsLayout>,
    /// The pipeline bound at execution; `None` when the layout binds
    /// compute pipelines itself.
    pub pipeline: Option<&'a Arc<Pipeline>>,
    /// Each stream's buffer and offset, one per layout stream.
    pub streams: &'a [(&'a Arc<Buffer>, u64)],
    /// How many sequences run, or at most run with `sequence_count`.
    pub sequences: u32,
    /// Where the driver builds the commands: a buffer with
    /// `INDIRECT_BUFFER` usage and the offset into it.
    pub preprocess: (&'a Arc<Buffer>, u64),
    /// The bytes from that offset the driver may use; at least what
    /// [`IndirectCommandsLayout::memory_requirements`] gives.
    pub preprocess_size: u64,
    /// A `u32` holding the sequence count, if the GPU decides it.
    pub sequence_count: Option<(&'a Arc<Buffer>, u64)>,
    /// `u32` sequence indices, for layouts with indexed sequences.
    pub sequence_indices: Option<(&'a Arc<Buffer>, u64)>,
}

impl<'a> GeneratedCommands<'a> {
    /// `sequences` sequences from `streams`, built in all of `preprocess`.
    pub fn new(
        layout: &'a Arc<IndirectCommandsLayout>,
        pipeline: Option<&'a Arc<Pipeline>>,
        streams: &'a [(&'a Arc<Buffer>, u64)],
        sequences: u32,
        preprocess: &'a Arc<Buffer>,
    ) -> Self {
        Self {
            layout,
            pipeline,
            streams,
            sequences,
            preprocess: (preprocess, 0),
            preprocess_size: preprocess.size(),
            sequence_count: None,
            sequence_indices: None,
        }
    }
}

/// What an indirect commands layout is made from.
#[derive(Clone, Copy, Debug)]
pub struct IndirectCommandsLayoutDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// Graphics, or compute with `deviceGeneratedCompute`.
    pub bind_point: vk::PipelineBindPoint,
    /// Explicit preprocessing, indexed sequences or unordered sequences.
    pub usage: vk::IndirectCommandsLayoutUsageFlagsNV,
    /// State tokens, then one action token.
    pub tokens: &'a [Token<'a>],
    /// Each stream's bytes per sequence.
    pub strides: &'a [u32],
}
