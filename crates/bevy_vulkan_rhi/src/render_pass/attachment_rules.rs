//! Checks for the layouts a render pass's attachments start and end in,
//! and for the features attachments need.

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::ImageLayout as Layout;

use super::rules::{references, UNUSABLE_LAYOUTS};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, RenderPassError};
use crate::capabilities::capability::Feature;
use crate::image::{aspects, has_aspect};

/// The feature layouts of depth or stencil alone need.
const SEPARATE_LAYOUTS: Feature = Feature::SEPARATE_DEPTH_STENCIL_LAYOUTS;

const DEPTH_STENCIL: Aspects =
    Aspects::from_raw(Aspects::DEPTH.as_raw() | Aspects::STENCIL.as_raw());

/// Checks `attachment` has a format, ends in a layout an image can be moved
/// to, starts in a defined one when it loads its contents, and names only
/// layouts that suit its format.
pub(super) fn check_attachment(attachment: &AttachmentDesc) -> Result<(), RenderPassError> {
    if attachment.format == vk::Format::UNDEFINED {
        return Err(RenderPassError::Invalid("an attachment has a format"));
    }
    let aspects = aspects(attachment.format);
    let own = (attachment.initial_layout, attachment.final_layout);
    let stencil = attachment.stencil_layouts;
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

/// Checks the stencil layout `reference` gives apart, if any, is one a
/// stencil can be in, beside a layout that isn't for the stencil alone.
pub(super) fn check_stencil_layout(reference: &AttachmentReference) -> Result<(), RenderPassError> {
    let Some(stencil) = reference.stencil_layout else {
        return Ok(());
    };
    if UNUSABLE_LAYOUTS.contains(&stencil) || !suits_stencil(stencil) {
        return Err(RenderPassError::Invalid(
            "a reference's stencil layout must be one for stencil",
        ));
    }
    if layout_aspects(reference.layout) == Some(Aspects::STENCIL) {
        return Err(RenderPassError::Invalid(
            "a reference gives its stencil layout once",
        ));
    }
    Ok(())
}

/// Checks a subpass can use an attachment of `format` for its depth and
/// stencil through `reference`, whose layouts must cover the aspects the
/// format has.
pub(super) fn check_depth_layout(
    reference: &AttachmentReference,
    format: vk::Format,
) -> Result<(), RenderPassError> {
    let aspects = aspects(format);
    let apart = reference.stencil_layout.is_some();
    let depth_for_stencil =
        aspects == Aspects::STENCIL && layout_aspects(reference.layout) == Some(Aspects::DEPTH);
    if suits_format(reference.layout, aspects, apart) && !depth_for_stencil {
        Ok(())
    } else {
        Err(RenderPassError::Invalid(
            "a depth/stencil reference's layouts must suit its format",
        ))
    }
}

/// Checks a subpass can read an input attachment of `format` through the
/// aspects `reference` names.
pub(super) fn check_input_aspects(
    reference: &AttachmentReference,
    format: vk::Format,
) -> Result<(), RenderPassError> {
    if has_aspect(format, reference.aspects) {
        Ok(())
    } else {
        Err(RenderPassError::Invalid(
            "an input attachment is read through aspects its format has",
        ))
    }
}

/// Checks the features `desc`'s attachments and their references need are
/// on, as `has` says.
pub(super) fn check_attachment_features(
    desc: &RenderPassDesc<'_>,
    has: impl Fn(Feature) -> bool,
) -> Result<(), RenderPassError> {
    let own = desc
        .attachments
        .iter()
        .flat_map(attachment_layouts)
        .filter_map(layout_feature);
    let referenced = desc
        .subpasses
        .iter()
        .flat_map(references)
        .filter_map(reference_feature);
    match own.chain(referenced).find(|feature| !has(*feature)) {
        Some(feature) => Err(RenderPassError::FeatureNotEnabled(feature.name())),
        None => Ok(()),
    }
}

/// The feature an image needs on to be in `layout`, if any.
fn layout_feature(layout: Layout) -> Option<Feature> {
    match layout {
        Layout::DEPTH_ATTACHMENT_OPTIMAL
        | Layout::DEPTH_READ_ONLY_OPTIMAL
        | Layout::STENCIL_ATTACHMENT_OPTIMAL
        | Layout::STENCIL_READ_ONLY_OPTIMAL => Some(SEPARATE_LAYOUTS),
        Layout::ATTACHMENT_FEEDBACK_LOOP_OPTIMAL_EXT => {
            Some(Feature::ATTACHMENT_FEEDBACK_LOOP_LAYOUT)
        }
        Layout::RENDERING_LOCAL_READ_KHR => Some(Feature::DYNAMIC_RENDERING_LOCAL_READ),
        _ => None,
    }
}

/// Every layout `attachment` starts or ends in.
fn attachment_layouts(attachment: &AttachmentDesc) -> impl Iterator<Item = Layout> {
    let own = [attachment.initial_layout, attachment.final_layout];
    let stencil = attachment.stencil_layouts;
    own.into_iter().chain(
        stencil
            .into_iter()
            .flat_map(|(initial, last)| [initial, last]),
    )
}

/// The feature `reference`'s layouts need on. Unused references may name
/// layouts of depth or stencil alone without theirs.
fn reference_feature(reference: &AttachmentReference) -> Option<Feature> {
    let unused = reference.attachment == vk::ATTACHMENT_UNUSED;
    [Some(reference.layout), reference.stencil_layout]
        .into_iter()
        .flatten()
        .filter_map(layout_feature)
        .find(|&feature| !unused || feature != SEPARATE_LAYOUTS)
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
pub(super) fn layout_aspects(layout: Layout) -> Option<Aspects> {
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
