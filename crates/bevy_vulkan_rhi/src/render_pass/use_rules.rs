//! Checks for how a render pass's subpasses use its attachments. No Vulkan
//! calls.

use alloc::collections::BTreeMap;

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::ImageLayout as Layout;

use super::attachment_rules::layout_aspects;
use super::rules::{referenced, references};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, RenderPassError, SubpassDesc};
use crate::image::aspects;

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

/// Checks the `attachments` that `subpass` draws color to have a color format,
/// and the one it tests depth or stencil against a format with one of those. As
/// a result, no attachment is both.
pub(super) fn check_use_formats(
    subpass: &SubpassDesc<'_>,
    attachments: &[AttachmentDesc],
) -> Result<(), RenderPassError> {
    let is_color = |reference: &AttachmentReference| {
        referenced(reference, attachments).map(|used| aspects(used.format) == Aspects::COLOR)
    };
    let mut colors = subpass.colors.iter().chain(subpass.resolves);
    if colors.any(|color| is_color(color) == Some(false)) {
        return Err(RenderPassError::Invalid(
            "color and resolve attachments have a color format",
        ));
    }
    if subpass.depth_stencil.as_ref().and_then(is_color) == Some(true) {
        return Err(RenderPassError::Invalid(
            "a depth/stencil attachment has a depth or stencil format",
        ));
    }
    Ok(())
}

/// Checks that `subpass` has each attachment it uses in one layout, and
/// preserves none of them.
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

/// Checks that each attachment of `desc` that is cleared can be written where
/// it is first used, which is when it is cleared.
pub(super) fn check_clears(desc: &RenderPassDesc<'_>) -> Result<(), RenderPassError> {
    const CLEAR: vk::AttachmentLoadOp = vk::AttachmentLoadOp::CLEAR;
    for (index, attachment) in (0..).zip(desc.attachments) {
        let first_use = desc.subpasses.iter().find_map(|subpass| {
            let mut uses = references(subpass);
            Some((subpass, uses.find(|used| used.attachment == index)?.layout))
        });
        let Some((subpass, layout)) = first_use else {
            continue;
        };
        if attachment.load_op == CLEAR && is_only_input(subpass, index) {
            return Err(RenderPassError::Invalid(
                "an attachment that is cleared isn't just an input at first",
            ));
        }
        if attachment.load_op == CLEAR && keeps_depth(layout)
            || attachment.stencil_load_op == CLEAR && keeps_stencil(layout)
        {
            return Err(RenderPassError::Invalid(
                "an attachment that is cleared isn't in a read-only layout at first",
            ));
        }
    }
    Ok(())
}

/// Whether `subpass` reads the attachment at `index` as an input, and doesn't
/// draw to it.
fn is_only_input(subpass: &SubpassDesc<'_>, index: u32) -> bool {
    names(subpass.inputs, index)
        && !names(subpass.colors, index)
        && !names(subpass.depth_stencil.as_slice(), index)
}

/// Whether color or depth can't be cleared in `layout`.
fn keeps_depth(layout: Layout) -> bool {
    matches!(
        layout,
        Layout::SHADER_READ_ONLY_OPTIMAL
            | Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
            | Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL
    )
}

/// Whether stencil can't be cleared in `layout`.
fn keeps_stencil(layout: Layout) -> bool {
    matches!(
        layout,
        Layout::SHADER_READ_ONLY_OPTIMAL
            | Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
            | Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL
    )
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
