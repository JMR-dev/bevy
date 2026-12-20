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
    /// Any stage; the coarsest and slowest choice.
    Any,
}

impl Shader {
    fn stage(self) -> vk::PipelineStageFlags2 {
        match self {
            Self::Vertex => vk::PipelineStageFlags2::VERTEX_SHADER,
            Self::Fragment => vk::PipelineStageFlags2::FRAGMENT_SHADER,
            Self::Compute => vk::PipelineStageFlags2::COMPUTE_SHADER,
            Self::Any => vk::PipelineStageFlags2::ALL_COMMANDS,
        }
    }
}

/// One way the GPU or host uses a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read as indirect draw or dispatch arguments.
    IndirectBuffer,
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
mod tests {
    use ash::vk;

    use super::*;

    const FRAGMENT: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::FRAGMENT_SHADER;
    const COMPUTE: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::COMPUTE_SHADER;

    #[test]
    fn read_after_write_makes_the_write_visible() {
        let masks = memory_masks(&[Access::TransferWrite], &[Access::VertexBuffer])
            .unwrap()
            .unwrap();
        assert_eq!(masks.src_stage, vk::PipelineStageFlags2::ALL_TRANSFER);
        assert_eq!(masks.src_access, vk::AccessFlags2::TRANSFER_WRITE);
        assert_eq!(
            masks.dst_stage,
            vk::PipelineStageFlags2::VERTEX_ATTRIBUTE_INPUT
        );
        assert_eq!(masks.dst_access, vk::AccessFlags2::VERTEX_ATTRIBUTE_READ);
    }

    #[test]
    fn write_after_read_needs_only_an_execution_dependency() {
        let masks = memory_masks(
            &[Access::ShaderSampledRead(Shader::Fragment)],
            &[Access::TransferWrite],
        )
        .unwrap()
        .unwrap();
        assert_eq!(masks.src_stage, FRAGMENT);
        assert_eq!(masks.src_access, vk::AccessFlags2::NONE);
        assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::ALL_TRANSFER);
        assert_eq!(masks.dst_access, vk::AccessFlags2::NONE);
    }

    #[test]
    fn read_after_read_needs_no_barrier() {
        let before = [Access::VertexBuffer, Access::IndexBuffer];
        let after = [Access::ShaderStorageRead(Shader::Compute)];
        assert_eq!(memory_masks(&before, &after), Ok(None));
    }

    #[test]
    fn several_readers_merge_their_stages() {
        let after = [
            Access::ShaderStorageRead(Shader::Compute),
            Access::IndirectBuffer,
        ];
        let masks = memory_masks(&[Access::ShaderStorageWrite(Shader::Compute)], &after)
            .unwrap()
            .unwrap();
        assert_eq!(
            masks.dst_stage,
            COMPUTE | vk::PipelineStageFlags2::DRAW_INDIRECT
        );
        assert_eq!(
            masks.dst_access,
            vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::INDIRECT_COMMAND_READ
        );
    }

    #[test]
    fn nothing_before_waits_for_nothing() {
        let masks = memory_masks(&[], &[Access::TransferWrite]).unwrap();
        assert_eq!(masks, None);
        let image = image_masks(&[], &[Access::TransferWrite], Contents::Discard)
            .unwrap()
            .unwrap();
        assert_eq!(image.masks.src_stage, vk::PipelineStageFlags2::NONE);
        assert_eq!(image.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(image.new_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
    }

    #[test]
    fn a_write_must_be_the_only_access() {
        let mixed = [Access::TransferWrite, Access::VertexBuffer];
        assert_eq!(
            memory_masks(&mixed, &[Access::VertexBuffer]),
            Err(BarrierError::WriteWithOtherAccesses)
        );
        assert_eq!(
            memory_masks(&[Access::VertexBuffer], &mixed),
            Err(BarrierError::WriteWithOtherAccesses)
        );
    }

    #[test]
    fn layout_changes_make_the_transition_visible() {
        let before = [Access::ColorAttachmentWrite];
        let after = [Access::ShaderSampledRead(Shader::Fragment)];
        let image = image_masks(&before, &after, Contents::Keep)
            .unwrap()
            .unwrap();
        assert_eq!(image.old_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        assert_eq!(image.new_layout, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        assert_eq!(
            image.masks.src_access,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
        );
        assert_eq!(
            image.masks.dst_access,
            vk::AccessFlags2::SHADER_SAMPLED_READ
        );
    }

    #[test]
    fn a_layout_change_after_reads_still_makes_its_write_visible() {
        let before = [Access::ShaderSampledRead(Shader::Fragment)];
        let after = [Access::TransferWrite];
        let image = image_masks(&before, &after, Contents::Keep)
            .unwrap()
            .unwrap();
        assert_eq!(image.masks.src_access, vk::AccessFlags2::NONE);
        assert_eq!(image.masks.dst_access, vk::AccessFlags2::TRANSFER_WRITE);
        assert_eq!(image.old_layout, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    }

    #[test]
    fn reads_in_one_layout_need_no_image_barrier() {
        let before = [Access::ShaderSampledRead(Shader::Fragment)];
        let after = [Access::ShaderSampledRead(Shader::Compute)];
        assert_eq!(image_masks(&before, &after, Contents::Keep), Ok(None));
    }

    #[test]
    fn accesses_in_one_set_must_share_a_layout() {
        let before = [
            Access::ShaderSampledRead(Shader::Fragment),
            Access::TransferRead,
        ];
        assert_eq!(
            image_masks(&before, &[Access::TransferWrite], Contents::Keep),
            Err(BarrierError::LayoutMismatch)
        );
    }

    #[test]
    fn present_and_discard_map_to_their_layouts() {
        let image = image_masks(
            &[Access::ColorAttachmentWrite],
            &[Access::Present],
            Contents::Keep,
        )
        .unwrap()
        .unwrap();
        assert_eq!(image.new_layout, vk::ImageLayout::PRESENT_SRC_KHR);
        assert_eq!(image.masks.dst_stage, vk::PipelineStageFlags2::NONE);
        assert_eq!(image.masks.dst_access, vk::AccessFlags2::NONE);

        let image = image_masks(
            &[Access::Present],
            &[Access::ColorAttachmentWrite],
            Contents::Discard,
        )
        .unwrap()
        .unwrap();
        assert_eq!(image.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(
            image.masks.dst_access,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
        );
    }

    #[test]
    fn host_accesses_use_the_host_stage() {
        let masks = memory_masks(&[Access::TransferWrite], &[Access::HostRead])
            .unwrap()
            .unwrap();
        assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::HOST);
        assert_eq!(masks.dst_access, vk::AccessFlags2::HOST_READ);
    }

    #[test]
    fn depth_accesses_cover_both_test_stages() {
        let tests = vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS;
        let info = Access::DepthStencilAttachmentWrite.info();
        assert_eq!(info.stage, tests);
        assert_eq!(
            info.layout,
            vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
        );
        assert_eq!(
            Access::DepthStencilAttachmentRead.info().layout,
            vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
        );
    }
}
