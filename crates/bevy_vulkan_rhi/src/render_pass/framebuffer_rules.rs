//! Checks for framebuffers: their size, and the image view they give each
//! attachment. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::ImageUsageFlags as Usage;

use super::rules::{keeps, layers_viewed};
use super::{AttachmentReference, RenderPassDesc, RenderPassError, SubpassDesc};
use crate::image::aspects;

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
#[derive(Clone, Debug)]
pub(crate) struct PassTargets {
    pub attachments: Vec<AttachmentTarget>,
    /// How many layers its view masks reach; 0 without multiview.
    pub layers_viewed: u32,
}

/// What a render pass needs of the image view it gets for one attachment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AttachmentTarget {
    pub format: vk::Format,
    pub samples: vk::SampleCountFlags,
    /// The usage each subpass's use of the attachment needs.
    pub usage: Usage,
    /// Whether any subpass uses or preserves the attachment.
    pub kept: bool,
    pub may_alias: bool,
}

/// The size of a framebuffer, or of one view in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TargetSize {
    pub extent: vk::Extent2D,
    pub layers: u32,
}

/// Which texels an image view covers, with its size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewPlace {
    pub image: vk::Image,
    /// The planes it covers of a multi-planar image; none for others.
    pub planes: vk::ImageAspectFlags,
    pub mip_level: u32,
    /// Its first layer, or depth slice of a 3D image.
    pub first_layer: u32,
}

/// What an image view offers a framebuffer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewFacts {
    pub place: ViewPlace,
    pub size: TargetSize,
    pub format: vk::Format,
    pub samples: vk::SampleCountFlags,
    pub usage: Usage,
    pub mip_levels: u32,
    pub identity_swizzle: bool,
    pub view_type: vk::ImageViewType,
    pub image_type: vk::ImageType,
}

impl PassTargets {
    /// What the render pass `desc` describes needs.
    pub(crate) fn of(desc: &RenderPassDesc<'_>) -> Self {
        let attachments = desc.attachments.iter().zip(0..);
        Self {
            attachments: attachments
                .map(|(attachment, index)| AttachmentTarget {
                    format: attachment.format,
                    samples: attachment.samples,
                    usage: usage_of(index, desc.subpasses),
                    kept: desc.subpasses.iter().any(|subpass| keeps(subpass, index)),
                    may_alias: attachment.may_alias,
                })
                .collect(),
            layers_viewed: layers_viewed(desc.subpasses),
        }
    }
}

/// The usage `subpasses` make of the attachment at `index`.
fn usage_of(index: u32, subpasses: &[SubpassDesc<'_>]) -> Usage {
    let used = |references: &[AttachmentReference], usage| {
        let named = references.iter().any(|r| r.attachment == index);
        if named {
            usage
        } else {
            Usage::empty()
        }
    };
    subpasses.iter().fold(Usage::empty(), |all, subpass| {
        all | used(subpass.colors, Usage::COLOR_ATTACHMENT)
            | used(subpass.resolves, Usage::COLOR_ATTACHMENT)
            | used(subpass.inputs, Usage::INPUT_ATTACHMENT)
            | used(
                subpass.depth_stencil.as_slice(),
                Usage::DEPTH_STENCIL_ATTACHMENT,
            )
    })
}

/// Checks a framebuffer of `size` is within `limits`, and gives the render
/// pass one of `views` per attachment, each like it and large enough. With
/// multiview, the views' layers are drawn into by view, not by layer.
pub(crate) fn check_framebuffer(
    pass: &PassTargets,
    views: &[ViewFacts],
    size: TargetSize,
    limits: &FramebufferLimits,
) -> Result<(), RenderPassError> {
    if views.len() != pass.attachments.len() {
        return Err(RenderPassError::Invalid(
            "a framebuffer needs one view per attachment",
        ));
    }
    check_size(size, limits)?;
    if pass.layers_viewed > 0 && size.layers != 1 {
        return Err(RenderPassError::Invalid(
            "a multiview framebuffer has one layer",
        ));
    }
    let layers = size.layers.max(pass.layers_viewed);
    for (view, attachment) in views.iter().zip(&pass.attachments) {
        check_view(view, attachment)?;
        check_view_size(view.size, size.extent, layers)?;
    }
    check_aliasing(views, &pass.attachments)
}

/// Checks that, of the `attachments` subpasses use or preserve, those whose
/// `views` share texels all say they may alias.
fn check_aliasing(
    views: &[ViewFacts],
    attachments: &[AttachmentTarget],
) -> Result<(), RenderPassError> {
    let kept: Vec<_> = views
        .iter()
        .zip(attachments)
        .filter(|(_, attachment)| attachment.kept)
        .collect();
    let unmarked = kept.iter().enumerate().any(|(index, (view, attachment))| {
        kept[index + 1..].iter().any(|(other, target)| {
            share_texels(view, other) && !(attachment.may_alias && target.may_alias)
        })
    });
    if unmarked {
        return Err(RenderPassError::Invalid(
            "attachments whose views share texels are all marked may_alias",
        ));
    }
    Ok(())
}

/// Whether two views, each of one mip level, cover any of the same texels.
fn share_texels(one: &ViewFacts, other: &ViewFacts) -> bool {
    let (a, b) = (one.place, other.place);
    let layers = |view: &ViewFacts| {
        let first = view.place.first_layer;
        first..first.saturating_add(view.size.layers)
    };
    let (a_layers, b_layers) = (layers(one), layers(other));
    let other_planes =
        !a.planes.is_empty() && !b.planes.is_empty() && !a.planes.intersects(b.planes);
    a.image == b.image
        && a.mip_level == b.mip_level
        && !other_planes
        && a_layers.start < b_layers.end
        && b_layers.start < a_layers.end
}

/// Checks a framebuffer's `size` is neither empty nor over `limits`.
fn check_size(size: TargetSize, limits: &FramebufferLimits) -> Result<(), RenderPassError> {
    let TargetSize { extent, layers } = size;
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
    match sizes.iter().find(|(value, max, _)| value > max) {
        Some(&(value, max, what)) => Err(RenderPassError::Limit { what, value, max }),
        None => Ok(()),
    }
}

/// Checks `view` can stand for `attachment`.
fn check_view(view: &ViewFacts, attachment: &AttachmentTarget) -> Result<(), RenderPassError> {
    let flat_depth = aspects(view.format) != vk::ImageAspectFlags::COLOR
        && view.image_type == vk::ImageType::TYPE_3D;
    let rules = [
        (
            view.format == attachment.format,
            "an image view's format is its attachment's",
        ),
        (
            view.samples == attachment.samples,
            "an image view has its attachment's sample count",
        ),
        (
            view.usage.contains(attachment.usage),
            "an image view allows each use of its attachment",
        ),
        (
            view.mip_levels == 1,
            "a framebuffer's image view covers one mip level",
        ),
        (
            view.identity_swizzle,
            "a framebuffer's image view has no swizzle",
        ),
        (
            view.view_type != vk::ImageViewType::TYPE_3D,
            "a framebuffer's image view isn't 3D",
        ),
        (
            !flat_depth,
            "a framebuffer's depth or stencil isn't a slice of a 3D image",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(RenderPassError::Invalid(reason)),
        None => Ok(()),
    }
}

fn check_view_size(
    view: TargetSize,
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

/// Checks `area` covers part of a framebuffer of `extent`, and nothing
/// outside it.
pub(crate) fn check_render_area(
    area: vk::Rect2D,
    extent: vk::Extent2D,
) -> Result<(), RenderPassError> {
    if area.extent.width == 0 || area.extent.height == 0 {
        return Err(RenderPassError::Invalid("a render area isn't empty"));
    }
    let inside = |offset: i32, length: u32, whole: u32| {
        u32::try_from(offset)
            .ok()
            .and_then(|start| start.checked_add(length))
            .is_some_and(|end| end <= whole)
    };
    if inside(area.offset.x, area.extent.width, extent.width)
        && inside(area.offset.y, area.extent.height, extent.height)
    {
        Ok(())
    } else {
        Err(RenderPassError::Invalid(
            "a render area stays inside its framebuffer",
        ))
    }
}
