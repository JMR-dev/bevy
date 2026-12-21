//! Synchronization2 barriers derived from how a resource is used before and
//! after, kept free of Vulkan calls so it can be unit tested.
//!
//! Callers describe each use of a resource as an [`Access`]. A set of
//! accesses either reads only or holds exactly one write, the rule the
//! derivation relies on.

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
    /// Written as a color attachment.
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
    /// Handed to the presentation engine.
    Present,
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
                A::COLOR_ATTACHMENT_WRITE,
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
        };
        AccessInfo {
            stage,
            access,
            layout,
            writes,
        }
    }
}

/// Stage and access masks for one barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarrierMasks {
    /// Stages that must finish first.
    pub src_stage: vk::PipelineStageFlags2,
    /// Writes to make available.
    pub src_access: vk::AccessFlags2,
    /// Stages that wait.
    pub dst_stage: vk::PipelineStageFlags2,
    /// Accesses the writes are made visible to.
    pub dst_access: vk::AccessFlags2,
}

/// Masks and layouts for one image barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageMasks {
    /// Stage and access masks.
    pub masks: BarrierMasks,
    /// Layout before the barrier.
    pub old_layout: vk::ImageLayout,
    /// Layout after the barrier.
    pub new_layout: vk::ImageLayout,
}

/// Whether an image's contents survive a barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    /// Keep the contents.
    Keep,
    /// Discard them, which lets the transition start from `UNDEFINED`.
    Discard,
}

/// Why accesses can't form a barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BarrierError {
    /// A set of accesses held a write and something else.
    #[error("a write must be the only access in its set")]
    WriteWithOtherAccesses,
    /// A set of image accesses needed different layouts.
    #[error("the accesses in one set need different image layouts")]
    LayoutMismatch,
}

/// Masks for a buffer or global memory barrier between `before` and `after`,
/// or `None` when no barrier is needed.
pub fn memory_masks(
    before: &[Access],
    after: &[Access],
) -> Result<Option<BarrierMasks>, BarrierError> {
    let before_writes = check_set(before)?;
    let after_writes = check_set(after)?;
    if before.is_empty() || (!before_writes && !after_writes) {
        return Ok(None);
    }
    Ok(Some(masks(before, after, before_writes)))
}

/// Masks and layouts for an image barrier between `before` and `after`, or
/// `None` when no barrier is needed. A layout change is itself a write, so
/// it is made visible to `after` even when `before` only read.
pub fn image_masks(
    before: &[Access],
    after: &[Access],
    contents: Contents,
) -> Result<Option<ImageMasks>, BarrierError> {
    let before_writes = check_set(before)?;
    let after_writes = check_set(after)?;
    let old_layout = match contents {
        Contents::Keep => common_layout(before)?,
        Contents::Discard => vk::ImageLayout::UNDEFINED,
    };
    let new_layout = common_layout(after)?;
    let transition = old_layout != new_layout;
    if !transition && (before.is_empty() || (!before_writes && !after_writes)) {
        return Ok(None);
    }
    Ok(Some(ImageMasks {
        masks: masks(before, after, before_writes || transition),
        old_layout,
        new_layout,
    }))
}

/// Masks and layouts for moving a resource between queue families. Unlike
/// [`image_masks`], these always exist: the release and acquire barriers are
/// needed even between reads. Buffers ignore the layouts.
pub fn ownership_masks(
    before: &[Access],
    after: &[Access],
    contents: Contents,
) -> Result<ImageMasks, BarrierError> {
    check_set(before)?;
    check_set(after)?;
    let old_layout = match contents {
        Contents::Keep => common_layout(before)?,
        Contents::Discard => vk::ImageLayout::UNDEFINED,
    };
    Ok(ImageMasks {
        masks: masks(before, after, true),
        old_layout,
        new_layout: common_layout(after)?,
    })
}

/// Whether `set` writes; fails when a write shares the set.
fn check_set(set: &[Access]) -> Result<bool, BarrierError> {
    let writes = set.iter().any(|access| access.info().writes);
    if writes && set.len() > 1 {
        return Err(BarrierError::WriteWithOtherAccesses);
    }
    Ok(writes)
}

fn masks(before: &[Access], after: &[Access], make_visible: bool) -> BarrierMasks {
    let union =
        |set: &[Access], pick: fn(AccessInfo) -> (vk::PipelineStageFlags2, vk::AccessFlags2)| {
            set.iter().fold(
                (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
                |(stage, access), item| {
                    let (more_stage, more_access) = pick(item.info());
                    (stage | more_stage, access | more_access)
                },
            )
        };
    let writes_only = |info: AccessInfo| {
        let access = if info.writes {
            info.access
        } else {
            vk::AccessFlags2::NONE
        };
        (info.stage, access)
    };
    let (src_stage, src_access) = union(before, writes_only);
    let (dst_stage, dst_access) = union(after, |info| (info.stage, info.access));
    BarrierMasks {
        src_stage,
        src_access,
        dst_stage,
        dst_access: if make_visible {
            dst_access
        } else {
            vk::AccessFlags2::NONE
        },
    }
}

/// The layout every access in `set` needs; `UNDEFINED` for an empty set.
fn common_layout(set: &[Access]) -> Result<vk::ImageLayout, BarrierError> {
    let mut layouts = set.iter().map(|access| access.info().layout);
    let Some(first) = layouts.next() else {
        return Ok(vk::ImageLayout::UNDEFINED);
    };
    if layouts.all(|layout| layout == first) {
        Ok(first)
    } else {
        Err(BarrierError::LayoutMismatch)
    }
}

#[cfg(test)]
mod accel_tests;
#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod micromap_tests;
#[cfg(test)]
mod optical_flow_tests;
#[cfg(test)]
mod tests;
