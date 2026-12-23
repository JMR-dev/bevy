//! Checks for render pass descriptions, the subpass a recording is in,
//! and the targets a subpass's pipelines must match. No Vulkan calls.

use ash::vk;

use super::attachment_rules::{check_attachment, check_depth_layout, check_stencil_layout};
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc};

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
    /// Whether `multiview` is enabled.
    pub multiview: bool,
    /// `maxMultiviewViewCount`.
    pub max_views: u32,
}

/// Which subpass of a render pass a recording is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SubpassProgress {
    current: u32,
    count: u32,
    multiview: bool,
}

impl SubpassProgress {
    /// The first of `count` subpasses, which render with multiview or not.
    pub(crate) fn new(count: u32, multiview: bool) -> Self {
        Self {
            current: 0,
            count,
            multiview,
        }
    }

    /// Whether the subpasses render with multiview.
    pub(crate) fn is_multiview(&self) -> bool {
        self.multiview
    }

    /// Moves to the next subpass, refusing past the last.
    pub(crate) fn advance(&mut self) -> Result<(), RenderPassError> {
        if self.current + 1 < self.count {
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
        if self.current + 1 == self.count {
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
    check_dependencies(desc.dependencies, count(desc.subpasses.len()))?;
    check_view_masks(desc, limits)
}

/// Checks a pipeline for `subpass` of a render pass whose subpasses have
/// `subpass_colors` color attachments each: one blend state per color,
/// and no view mask of its own.
pub(crate) fn check_subpass_target(
    subpass_colors: &[u32],
    subpass: u32,
    blended: u32,
    view_mask: u32,
) -> Result<(), RenderPassError> {
    let Some(&colors) = subpass_colors.get(subpass as usize) else {
        return Err(RenderPassError::Invalid(
            "the pipeline names no subpass of the render pass",
        ));
    };
    if blended != colors {
        return Err(RenderPassError::Invalid(
            "a subpass pipeline blends exactly its subpass's color attachments",
        ));
    }
    if view_mask != 0 {
        return Err(RenderPassError::Invalid(
            "a render pass pipeline takes its views from the subpass",
        ));
    }
    Ok(())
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

fn check_subpass(
    subpass: &SubpassDesc<'_>,
    attachments: &[AttachmentDesc],
    limits: &RenderPassLimits,
) -> Result<(), RenderPassError> {
    let colors = count(subpass.colors.len());
    if colors > limits.max_color_attachments {
        return Err(RenderPassError::Limit {
            what: "maxColorAttachments",
            value: colors,
            max: limits.max_color_attachments,
        });
    }
    if !subpass.resolves.is_empty() && subpass.resolves.len() != subpass.colors.len() {
        return Err(RenderPassError::Invalid(
            "resolves need one per color attachment",
        ));
    }
    for reference in references(subpass) {
        check_reference(reference, count(attachments.len()))?;
    }
    let depth_stencil = subpass
        .depth_stencil
        .and_then(|reference| Some((reference, referenced(&reference, attachments)?)));
    if let Some((reference, attachment)) = depth_stencil {
        check_depth_layout(&reference, attachment.format)?;
    }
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

fn check_dependencies(
    dependencies: &[SubpassDependency],
    subpasses: u32,
) -> Result<(), RenderPassError> {
    let external = vk::SUBPASS_EXTERNAL;
    let named = |subpass| subpass == external || subpass < subpasses;
    for dependency in dependencies {
        let (src, dst) = (dependency.src_subpass, dependency.dst_subpass);
        if !named(src) || !named(dst) {
            return Err(RenderPassError::Invalid("a dependency names no subpass"));
        }
        if src == external && dst == external {
            return Err(RenderPassError::Invalid(
                "a dependency can't be external at both ends",
            ));
        }
        if src != external && dst != external && src > dst {
            return Err(RenderPassError::Invalid(
                "a dependency can't run from a later subpass to an earlier one",
            ));
        }
    }
    Ok(())
}

fn check_view_masks(
    desc: &RenderPassDesc<'_>,
    limits: &RenderPassLimits,
) -> Result<(), RenderPassError> {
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
        _ => check_view_count(layers_viewed(desc.subpasses), limits.max_views),
    }
}

/// Checks view masks reaching `views` views stay within the device's `max`.
fn check_view_count(views: u32, max: u32) -> Result<(), RenderPassError> {
    if views > max {
        return Err(RenderPassError::Limit {
            what: "maxMultiviewViewCount",
            value: views,
            max,
        });
    }
    Ok(())
}

/// The device limits framebuffers are checked against.
#[derive(Clone, Copy, Debug)]
pub struct FramebufferLimits {
    /// `maxFramebufferWidth`.
    pub max_width: u32,
    /// `maxFramebufferHeight`.
    pub max_height: u32,
    /// `maxFramebufferLayers`.
    pub max_layers: u32,
}

/// What a render pass needs of its framebuffers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PassTargets {
    pub attachments: u32,
    /// How many layers its view masks reach; 0 without multiview.
    pub layers_viewed: u32,
}

/// The size of a framebuffer, or of one view in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TargetSize {
    pub extent: vk::Extent2D,
    pub layers: u32,
}

/// How many layers the subpasses' view masks reach.
pub(crate) fn layers_viewed(subpasses: &[SubpassDesc<'_>]) -> u32 {
    let views = subpasses.iter().fold(0, |all, s| all | s.view_mask);
    u32::BITS - views.leading_zeros()
}

/// Checks a framebuffer of `size` is within `limits`, and gives the render
/// pass one of `views` per attachment, each large enough.
pub(crate) fn check_framebuffer(
    pass: PassTargets,
    views: &[TargetSize],
    size: TargetSize,
    limits: &FramebufferLimits,
) -> Result<(), RenderPassError> {
    let TargetSize { extent, layers } = size;
    if count(views.len()) != pass.attachments {
        return Err(RenderPassError::Invalid(
            "a framebuffer needs one view per attachment",
        ));
    }
    if extent.width == 0 || extent.height == 0 || layers == 0 {
        return Err(RenderPassError::Invalid(
            "a framebuffer needs a size and at least one layer",
        ));
    }
    let sizes = [
        (extent.width, limits.max_width, "maxFramebufferWidth"),
        (extent.height, limits.max_height, "maxFramebufferHeight"),
        (layers, limits.max_layers, "maxFramebufferLayers"),
    ];
    if let Some(&(value, max, what)) = sizes.iter().find(|(value, max, _)| value > max) {
        return Err(RenderPassError::Limit { what, value, max });
    }
    let layers = layers.max(pass.layers_viewed);
    views
        .iter()
        .try_for_each(|view| check_view_size(view, extent, layers))
}

fn check_view_size(
    view: &TargetSize,
    extent: vk::Extent2D,
    layers: u32,
) -> Result<(), RenderPassError> {
    if view.extent.width < extent.width || view.extent.height < extent.height {
        return Err(RenderPassError::Invalid(
            "an image view is smaller than the framebuffer",
        ));
    }
    if view.layers < layers {
        return Err(RenderPassError::Invalid("an image view has too few layers"));
    }
    Ok(())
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
