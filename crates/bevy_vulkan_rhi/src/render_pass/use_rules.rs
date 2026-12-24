//! Checks for how a render pass's subpasses use its attachments. No Vulkan
//! calls.

use alloc::collections::BTreeMap;

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::ImageLayout as Layout;

use super::attachment_rules::layout_aspects;
use super::rules::references;
use super::{AttachmentReference, RenderPassError, SubpassDesc};

/// Checks each attachment `subpass` uses is in a layout for that use.
pub(super) fn check_use_layouts(subpass: &SubpassDesc<'_>) -> Result<(), RenderPassError> {
    let suits = |references: &[AttachmentReference], suited: fn(Layout) -> bool| {
        references
            .iter()
            .all(|reference| !is_used(reference) || suited(reference.layout))
    };
    if !suits(subpass.colors, is_for_color) || !suits(subpass.resolves, is_for_color) {
        return Err(RenderPassError::Invalid(
            "color and resolve attachments are in a layout for writing color",
        ));
    }
    if !suits(subpass.depth_stencil.as_slice(), is_for_depth_stencil) {
        return Err(RenderPassError::Invalid(
            "a depth/stencil attachment is in a layout for depth or stencil",
        ));
    }
    if !suits(subpass.inputs, is_for_input) {
        return Err(RenderPassError::Invalid(
            "input attachments are in a layout shaders can read",
        ));
    }
    Ok(())
}

/// Checks that `subpass` has each attachment it uses in one layout, uses none
/// for both color and depth/stencil, and preserves none of them.
pub(super) fn check_shared_uses(subpass: &SubpassDesc<'_>) -> Result<(), RenderPassError> {
    let mut layouts = BTreeMap::new();
    for reference in references(subpass).filter(|reference| is_used(reference)) {
        let first = *layouts
            .entry(reference.attachment)
            .or_insert(reference.layout);
        if first != reference.layout {
            return Err(RenderPassError::Invalid(
                "a subpass uses an attachment in one layout",
            ));
        }
    }
    let depth = subpass.depth_stencil.filter(is_used);
    if depth.is_some_and(|depth| names(subpass.colors, depth.attachment)) {
        return Err(RenderPassError::Invalid(
            "a subpass uses an attachment for color or for depth/stencil, not both",
        ));
    }
    if subpass
        .preserve
        .iter()
        .any(|index| layouts.contains_key(index))
    {
        return Err(RenderPassError::Invalid(
            "a subpass preserves only attachments it doesn't use",
        ));
    }
    Ok(())
}

/// Whether one of `references` is to the attachment at `index`.
fn names(references: &[AttachmentReference], index: u32) -> bool {
    references
        .iter()
        .any(|reference| reference.attachment == index)
}

fn is_used(reference: &AttachmentReference) -> bool {
    reference.attachment != vk::ATTACHMENT_UNUSED
}

/// Whether a color or resolve attachment can be in `layout`. The rules don't
/// name `DEPTH_STENCIL_READ_ONLY_OPTIMAL`, but no image with a color format can
/// be in that.
fn is_for_color(layout: Layout) -> bool {
    let read_only = matches!(
        layout,
        Layout::SHADER_READ_ONLY_OPTIMAL | Layout::READ_ONLY_OPTIMAL
    );
    !read_only && layout_aspects(layout).is_none_or(|aspects| aspects == Aspects::COLOR)
}

fn is_for_depth_stencil(layout: Layout) -> bool {
    !matches!(
        layout,
        Layout::COLOR_ATTACHMENT_OPTIMAL | Layout::SHADER_READ_ONLY_OPTIMAL
    )
}

fn is_for_input(layout: Layout) -> bool {
    !matches!(
        layout,
        Layout::COLOR_ATTACHMENT_OPTIMAL
            | Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
            | Layout::DEPTH_ATTACHMENT_OPTIMAL
            | Layout::STENCIL_ATTACHMENT_OPTIMAL
            | Layout::ATTACHMENT_OPTIMAL
    )
}
