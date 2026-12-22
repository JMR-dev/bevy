//! Where a barrier may be recorded, and the dependency flags it needs
//! there. No Vulkan calls.

use ash::vk;

use super::CommandError;
use crate::barrier::BarrierMasks;

/// The stages barriers inside rendering may name.
const FRAMEBUFFER_SPACE: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::from_raw(
    vk::PipelineStageFlags2::FRAGMENT_SHADER.as_raw()
        | vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS.as_raw()
        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS.as_raw()
        | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT.as_raw(),
);

/// The accesses barriers for tile image reads may name.
const ATTACHMENTS: vk::AccessFlags2 = vk::AccessFlags2::from_raw(
    vk::AccessFlags2::COLOR_ATTACHMENT_READ.as_raw()
        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE.as_raw()
        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ.as_raw()
        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw(),
);

/// Which local reads inside rendering the device has on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LocalReads {
    /// None.
    Off,
    /// Only `VK_EXT_shader_tile_image`'s, which read attachments.
    TileImages,
    /// `dynamicRenderingLocalRead`.
    On,
}

/// Where in a list a barrier is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BarrierPlace {
    OutsideRendering,
    RenderPass,
    DynamicRendering { views: u32, reads: LocalReads },
}

/// What a barrier covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BarrierScope {
    Memory,
    Buffer,
    Image { changes_layout: bool },
}

/// The flags for a barrier of `masks` over `scope` at `place`, or why it
/// can't be recorded there.
pub(super) fn barrier_flags(
    place: BarrierPlace,
    scope: BarrierScope,
    masks: &BarrierMasks,
) -> Result<vk::DependencyFlags, CommandError> {
    match place {
        BarrierPlace::OutsideRendering => Ok(vk::DependencyFlags::empty()),
        BarrierPlace::RenderPass => Err(CommandError::Invalid(
            "a render pass orders its work with subpass dependencies, not barriers",
        )),
        BarrierPlace::DynamicRendering { views, reads } => {
            check_local_read(reads, scope, masks)?;
            let by_region = vk::DependencyFlags::BY_REGION;
            if views > 1 {
                Ok(by_region | vk::DependencyFlags::VIEW_LOCAL)
            } else {
                Ok(by_region)
            }
        }
    }
}

/// Checks a barrier inside dynamic rendering is one that `reads` allow.
fn check_local_read(
    reads: LocalReads,
    scope: BarrierScope,
    masks: &BarrierMasks,
) -> Result<(), CommandError> {
    let accesses = masks.src_access | masks.dst_access;
    let allowed = match reads {
        LocalReads::Off => false,
        LocalReads::TileImages => scope == BarrierScope::Memory && ATTACHMENTS.contains(accesses),
        LocalReads::On => true,
    };
    if !allowed {
        return Err(CommandError::InsideRendering(
            "barriers other than for local reads",
        ));
    }
    if !FRAMEBUFFER_SPACE.contains(masks.src_stage | masks.dst_stage) {
        return Err(CommandError::Invalid(
            "a barrier inside rendering orders only fragment shaders and attachments",
        ));
    }
    let changes_layout = BarrierScope::Image {
        changes_layout: true,
    };
    if scope == changes_layout {
        return Err(CommandError::Invalid(
            "an image keeps its layout inside rendering",
        ));
    }
    Ok(())
}
