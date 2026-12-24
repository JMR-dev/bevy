//! Which render passes are compatible, so that what is made for one works in the
//! other. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::rules::referenced;
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc};

/// What compatible render passes have in common: all but the layouts, load and
/// store operations of their attachments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PassShape {
    subpasses: Vec<SubpassShape>,
    dependencies: Vec<SubpassDependency>,
    correlated_view_masks: Vec<u32>,
}

/// What a subpass uses, with `None` for unused attachments.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SubpassShape {
    colors: Vec<Option<AttachmentShape>>,
    /// Empty in a pass with one subpass, whose resolves don't matter.
    resolves: Vec<Option<AttachmentShape>>,
    depth_stencil: Option<AttachmentShape>,
    /// Each with the aspects it is read through.
    inputs: Vec<(Option<AttachmentShape>, vk::ImageAspectFlags)>,
    view_mask: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AttachmentShape {
    format: vk::Format,
    samples: vk::SampleCountFlags,
    may_alias: bool,
}

impl PassShape {
    pub(super) fn of(desc: &RenderPassDesc<'_>) -> Self {
        let resolves = desc.subpasses.len() > 1;
        let subpasses = desc.subpasses.iter();
        Self {
            subpasses: subpasses
                .map(|subpass| SubpassShape::of(subpass, desc.attachments, resolves))
                .collect(),
            dependencies: desc.dependencies.to_vec(),
            correlated_view_masks: desc.correlated_view_masks.to_vec(),
        }
    }
}

impl SubpassShape {
    /// The shape of `subpass`, with what it resolves to if `resolves`.
    fn of(subpass: &SubpassDesc<'_>, attachments: &[AttachmentDesc], resolves: bool) -> Self {
        let shape = |reference: &AttachmentReference| {
            referenced(reference, attachments).map(|used| AttachmentShape {
                format: used.format,
                samples: used.samples,
                may_alias: used.may_alias,
            })
        };
        let resolved = if resolves { subpass.resolves } else { &[] };
        Self {
            colors: without_unused_end(subpass.colors.iter().map(shape)),
            resolves: without_unused_end(resolved.iter().map(shape)),
            depth_stencil: subpass.depth_stencil.as_ref().and_then(shape),
            inputs: subpass
                .inputs
                .iter()
                .map(|input| (shape(input), input.aspects))
                .collect(),
            view_mask: subpass.view_mask,
        }
    }
}

/// The shapes without unused ones at the end, which is the same as listing
/// fewer.
fn without_unused_end(
    shapes: impl Iterator<Item = Option<AttachmentShape>>,
) -> Vec<Option<AttachmentShape>> {
    let mut shapes: Vec<_> = shapes.collect();
    let used = shapes.iter().rposition(Option::is_some);
    shapes.truncate(used.map_or(0, |last| last + 1));
    shapes
}
