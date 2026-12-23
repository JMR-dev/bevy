//! Checks for the layouts a render pass's attachments start and end in.

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::ImageLayout as Layout;

use super::RenderPassError;
use crate::image::aspects;

/// The most structs an attachment's `pNext` chain is searched for. Vulkan
/// defines fewer that extend one, each allowed once.
const MAX_CHAIN: usize = 8;

const DEPTH_STENCIL: Aspects =
    Aspects::from_raw(Aspects::DEPTH.as_raw() | Aspects::STENCIL.as_raw());

/// Checks `attachment` ends in a layout an image can be moved to, starts
/// in a defined one when it loads its contents, and names only layouts
/// that suit its format.
pub(super) fn check_attachment(
    attachment: &vk::AttachmentDescription2<'_>,
) -> Result<(), RenderPassError> {
    let aspects = aspects(attachment.format);
    let own = (attachment.initial_layout, attachment.final_layout);
    let stencil = stencil_layouts(attachment);
    let has_stencil = aspects.contains(Aspects::STENCIL);
    check_moves(own, attachment.load_op, aspects != Aspects::STENCIL)?;
    check_moves(
        stencil.unwrap_or(own),
        attachment.stencil_load_op,
        has_stencil,
    )?;

    let own_fit = [own.0, own.1]
        .iter()
        .all(|&layout| suits_format(layout, aspects, stencil.is_some()));
    let stencil_fit =
        stencil.is_none_or(|(initial, last)| suits_stencil(initial) && suits_stencil(last));
    if own_fit && stencil_fit {
        Ok(())
    } else {
        Err(RenderPassError::Invalid(
            "an attachment's layouts must suit its format",
        ))
    }
}

/// Checks the layouts some of an attachment's aspects start and end in.
/// Their load operation counts only when the format has them, as `present`
/// says.
fn check_moves(
    (initial, last): (Layout, Layout),
    load: vk::AttachmentLoadOp,
    present: bool,
) -> Result<(), RenderPassError> {
    if matches!(last, Layout::UNDEFINED | Layout::PREINITIALIZED) {
        return Err(RenderPassError::Invalid(
            "an attachment can't end UNDEFINED or PREINITIALIZED",
        ));
    }
    if present && load == vk::AttachmentLoadOp::LOAD && initial == Layout::UNDEFINED {
        return Err(RenderPassError::Invalid(
            "an attachment that loads its contents can't start UNDEFINED",
        ));
    }
    Ok(())
}

/// The aspects `layout` is for, or `None` when it is for any.
fn layout_aspects(layout: Layout) -> Option<Aspects> {
    match layout {
        Layout::COLOR_ATTACHMENT_OPTIMAL => Some(Aspects::COLOR),
        Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
        | Layout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
        | Layout::DEPTH_ATTACHMENT_STENCIL_READ_ONLY_OPTIMAL
        | Layout::DEPTH_READ_ONLY_STENCIL_ATTACHMENT_OPTIMAL => Some(DEPTH_STENCIL),
        Layout::DEPTH_ATTACHMENT_OPTIMAL | Layout::DEPTH_READ_ONLY_OPTIMAL => Some(Aspects::DEPTH),
        Layout::STENCIL_ATTACHMENT_OPTIMAL | Layout::STENCIL_READ_ONLY_OPTIMAL => {
            Some(Aspects::STENCIL)
        }
        _ => None,
    }
}

/// Whether an attachment whose format has `aspects` can name `layout`. A
/// layout for depth alone needs the stencil's given apart, unless the
/// format has only depth.
fn suits_format(layout: Layout, aspects: Aspects, stencil_apart: bool) -> bool {
    match layout_aspects(layout) {
        None => true,
        Some(DEPTH_STENCIL) => aspects != Aspects::COLOR,
        Some(Aspects::DEPTH) if stencil_apart => aspects != Aspects::COLOR,
        Some(named) => named == aspects,
    }
}

/// Whether `layout` can be given apart for an attachment's stencil.
fn suits_stencil(layout: Layout) -> bool {
    layout_aspects(layout).is_none_or(|named| named == Aspects::STENCIL)
}

/// The first and last layouts chained for an attachment's stencil, when
/// they are given apart from its own.
fn stencil_layouts(attachment: &vk::AttachmentDescription2<'_>) -> Option<(Layout, Layout)> {
    let mut next = attachment.p_next.cast::<vk::BaseInStructure<'_>>();
    for _ in 0..MAX_CHAIN {
        // SAFETY: the chain is null or a live Vulkan struct, which starts
        // with these fields; Vulkan itself reads it the same way.
        let base = unsafe { next.as_ref() }?;
        if base.s_type == vk::StructureType::ATTACHMENT_DESCRIPTION_STENCIL_LAYOUT {
            // SAFETY: the type says which struct this is.
            let layouts = unsafe { &*next.cast::<vk::AttachmentDescriptionStencilLayout<'_>>() };
            return Some((layouts.stencil_initial_layout, layouts.stencil_final_layout));
        }
        next = base.p_next.cast();
    }
    None
}
