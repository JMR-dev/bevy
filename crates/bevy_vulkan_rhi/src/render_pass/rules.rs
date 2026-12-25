//! Checks for render pass descriptions, the subpass a recording is in,
//! and the targets a subpass's pipelines must match. No Vulkan calls.

use ash::vk;

use super::attachment_rules::{
    check_attachment, check_depth_layout, check_input_aspects, check_stencil_layout,
};
use super::sample_rules::{check_subpass_samples, SampleMixing, SubpassSamples};
use super::use_rules::{check_clears, check_shared_uses, check_use_formats, check_use_layouts};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDesc};

/// Why a render pass, framebuffer or subpass step is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RenderPassError {
    /// The description breaks one of Vulkan's rules.
    #[error("invalid render pass: {0}")]
    Invalid(&'static str),
    /// The description needs a feature that wasn't enabled.
    #[error("this render pass needs the {0} feature")]
    FeatureNotEnabled(&'static str),
    /// A count is over the device's limit.
    #[error("{what} is {value}, over the limit of {max}")]
    Limit {
        /// The limit's name.
        what: &'static str,
        /// The value given.
        value: u32,
        /// The limit.
        max: u32,
    },
}

/// The features and limits render passes are checked against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RenderPassLimits {
    /// `maxColorAttachments`.
    pub max_color_attachments: u32,
    /// `maxPerStageDescriptorInputAttachments`.
    pub max_input_attachments: u32,
    /// Whether `multiview` is enabled.
    pub multiview: bool,
    /// `maxMultiviewViewCount`.
    pub max_views: u32,
    /// How far a subpass's color, depth and pipeline sample counts differ.
    pub mixing: SampleMixing,
    /// Whether `multisampledRenderToSingleSampled` is enabled, which lets
    /// the counts of a subpass's colors differ.
    pub mixed_colors: bool,
}

/// What a subpass's pipelines draw into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SubpassTargets {
    /// Its color attachments' formats, `UNDEFINED` for unused ones.
    pub color_formats: Vec<vk::Format>,
    pub samples: SubpassSamples,
    /// The views it renders; 0 without multiview.
    pub view_mask: u32,
}

impl SubpassTargets {
    /// Those `subpass` uses of `attachments`.
    pub(super) fn of(subpass: &SubpassDesc<'_>, attachments: &[AttachmentDesc]) -> Self {
        let format = |color: &AttachmentReference| {
            referenced(color, attachments).map_or(vk::Format::UNDEFINED, |used| used.format)
        };
        Self {
            color_formats: subpass.colors.iter().map(format).collect(),
            samples: SubpassSamples::of(subpass, attachments),
            view_mask: subpass.view_mask,
        }
    }
}

/// Which subpass of a render pass a recording is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SubpassProgress {
    current: usize,
    /// How many views each subpass renders; 0 without multiview.
    views: Vec<u32>,
}

impl SubpassProgress {
    /// The first of the subpasses that render `views` views each.
    pub(crate) fn new(views: Vec<u32>) -> Self {
        Self { current: 0, views }
    }

    /// How many views the subpass in progress renders; 0 without
    /// multiview.
    pub(crate) fn views(&self) -> u32 {
        self.views.get(self.current).copied().unwrap_or(0)
    }

    /// Moves to the next subpass, refusing past the last.
    pub(crate) fn advance(&mut self) -> Result<(), RenderPassError> {
        if self.current + 1 < self.views.len() {
            self.current += 1;
            Ok(())
        } else {
            Err(RenderPassError::Invalid(
                "the render pass has no next subpass",
            ))
        }
    }

    /// Checks the subpass in progress is the last, so the pass can end.
    pub(crate) fn check_last(&self) -> Result<(), RenderPassError> {
        if self.current + 1 == self.views.len() {
            Ok(())
        } else {
            Err(RenderPassError::Invalid(
                "subpasses remain before the render pass can end",
            ))
        }
    }
}

/// Layouts an attachment reference can't name.
pub(super) const UNUSABLE_LAYOUTS: [vk::ImageLayout; 3] = [
    vk::ImageLayout::UNDEFINED,
    vk::ImageLayout::PREINITIALIZED,
    vk::ImageLayout::PRESENT_SRC_KHR,
];

/// Checks `desc` against Vulkan's rules and the device's `limits`.
pub(crate) fn check_render_pass(
    desc: &RenderPassDesc<'_>,
    limits: &RenderPassLimits,
) -> Result<(), RenderPassError> {
    if desc.subpasses.is_empty() {
        return Err(RenderPassError::Invalid("a render pass needs a subpass"));
    }
    desc.attachments.iter().try_for_each(check_attachment)?;
    for subpass in desc.subpasses {
        check_subpass(subpass, desc.attachments, limits)?;
    }
    check_clears(desc)?;
    check_view_masks(desc, limits)
}

/// Checks a pipeline for `subpass` of a render pass whose subpasses draw
/// into `targets`: one blend state per color, and no view mask of its own.
/// Returns what that subpass draws into.
pub(crate) fn check_subpass_target(
    targets: &[SubpassTargets],
    subpass: u32,
    blended: u32,
    view_mask: u32,
) -> Result<&SubpassTargets, RenderPassError> {
    let Some(target) = targets.get(subpass as usize) else {
        return Err(RenderPassError::Invalid(
            "the pipeline names no subpass of the render pass",
        ));
    };
    if blended != count(target.color_formats.len()) {
        return Err(RenderPassError::Invalid(
            "a subpass pipeline blends exactly its subpass's color attachments",
        ));
    }
    if view_mask != 0 {
        return Err(RenderPassError::Invalid(
            "a render pass pipeline takes its views from the subpass",
        ));
    }
    Ok(target)
}

/// Every attachment reference `subpass` makes.
pub(super) fn references<'a>(
    subpass: &'a SubpassDesc<'_>,
) -> impl Iterator<Item = &'a AttachmentReference> {
    subpass
        .colors
        .iter()
        .chain(subpass.resolves)
        .chain(subpass.inputs)
        .chain(subpass.depth_stencil.as_ref())
}

/// Whether `subpass` uses or preserves the attachment at `index`.
pub(super) fn keeps(subpass: &SubpassDesc<'_>, index: u32) -> bool {
    references(subpass).any(|reference| reference.attachment == index)
        || subpass.preserve.contains(&index)
}

fn check_subpass(
    subpass: &SubpassDesc<'_>,
    attachments: &[AttachmentDesc],
    limits: &RenderPassLimits,
) -> Result<(), RenderPassError> {
    check_limit(
        "maxColorAttachments",
        count(subpass.colors.len()),
        limits.max_color_attachments,
    )?;
    check_limit(
        "maxPerStageDescriptorInputAttachments",
        count(subpass.inputs.len()),
        limits.max_input_attachments,
    )?;
    if !subpass.resolves.is_empty() && subpass.resolves.len() != subpass.colors.len() {
        return Err(RenderPassError::Invalid(
            "resolves need one per color attachment",
        ));
    }
    for reference in references(subpass) {
        check_reference(reference, count(attachments.len()))?;
    }
    check_use_layouts(subpass)?;
    check_use_formats(subpass, attachments)?;
    check_shared_uses(subpass)?;
    let depth_stencil = subpass
        .depth_stencil
        .and_then(|reference| Some((reference, referenced(&reference, attachments)?)));
    if let Some((reference, attachment)) = depth_stencil {
        check_depth_layout(&reference, attachment.format)?;
    }
    for input in subpass.inputs {
        if let Some(attachment) = referenced(input, attachments) {
            check_input_aspects(input, attachment.format)?;
        }
    }
    check_subpass_samples(subpass, attachments, limits.mixing, limits.mixed_colors)?;
    // `ATTACHMENT_UNUSED` is past every attachment, so this refuses it too.
    if subpass
        .preserve
        .iter()
        .any(|&index| index as usize >= attachments.len())
    {
        return Err(RenderPassError::Invalid("preserved attachments must exist"));
    }
    Ok(())
}

/// The attachment `reference` names, or `None` when it's unused.
pub(super) fn referenced<'a>(
    reference: &AttachmentReference,
    attachments: &'a [AttachmentDesc],
) -> Option<&'a AttachmentDesc> {
    attachments.get(reference.attachment as usize)
}

fn check_reference(
    reference: &AttachmentReference,
    attachments: u32,
) -> Result<(), RenderPassError> {
    check_stencil_layout(reference)?;
    if reference.attachment == vk::ATTACHMENT_UNUSED {
        return Ok(());
    }
    if reference.attachment >= attachments {
        return Err(RenderPassError::Invalid(
            "an attachment reference names no attachment",
        ));
    }
    if UNUSABLE_LAYOUTS.contains(&reference.layout) {
        return Err(RenderPassError::Invalid(
            "attachment references can't be UNDEFINED, PREINITIALIZED or PRESENT_SRC",
        ));
    }
    Ok(())
}

fn check_view_masks(
    desc: &RenderPassDesc<'_>,
    limits: &RenderPassLimits,
) -> Result<(), RenderPassError> {
    if share_views(desc.correlated_view_masks) {
        return Err(RenderPassError::Invalid(
            "correlated view masks don't share views",
        ));
    }
    let viewed = desc.subpasses.iter().filter(|s| s.view_mask != 0).count();
    match viewed {
        0 if !desc.correlated_view_masks.is_empty() => Err(RenderPassError::Invalid(
            "correlated view masks need multiview subpasses",
        )),
        0 => Ok(()),
        some if some != desc.subpasses.len() => Err(RenderPassError::Invalid(
            "every subpass sets a view mask, or none does",
        )),
        _ if !limits.multiview => Err(RenderPassError::FeatureNotEnabled("multiview")),
        _ => check_limit(
            "maxMultiviewViewCount",
            layers_viewed(desc.subpasses),
            limits.max_views,
        ),
    }
}

/// Whether a view is in more than one of `masks`.
fn share_views(masks: &[u32]) -> bool {
    let mut seen = 0;
    masks.iter().any(|mask| {
        let shared = seen & mask != 0;
        seen |= mask;
        shared
    })
}

/// Checks `value` is within the device's limit named `what`.
fn check_limit(what: &'static str, value: u32, max: u32) -> Result<(), RenderPassError> {
    if value > max {
        return Err(RenderPassError::Limit { what, value, max });
    }
    Ok(())
}

/// How many layers the subpasses' view masks reach.
pub(crate) fn layers_viewed(subpasses: &[SubpassDesc<'_>]) -> u32 {
    let views = subpasses.iter().fold(0, |all, s| all | s.view_mask);
    u32::BITS - views.leading_zeros()
}

/// How many clear values beginning a pass with `attachments` takes: up to
/// the last one cleared.
pub(crate) fn clears_needed(attachments: &[AttachmentDesc]) -> u32 {
    let clear = vk::AttachmentLoadOp::CLEAR;
    attachments
        .iter()
        .rposition(|attachment| attachment.load_op == clear || attachment.stencil_load_op == clear)
        .map_or(0, |last| count(last + 1))
}

/// A slice length as Vulkan's `u32` count, saturating far past any limit.
pub(super) fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}
