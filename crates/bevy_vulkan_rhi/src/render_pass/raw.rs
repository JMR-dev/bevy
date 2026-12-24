//! Turns a checked render pass description into Vulkan's structs, chaining
//! what needs it, and creates the handle.

use alloc::vec;
use alloc::vec::Vec;

use ash::vk;

use super::rules::references;
use super::{AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

#[cfg(test)]
mod tests;

/// One subpass's attachment references, in lists by use.
struct RawReferences<'a> {
    colors: Vec<vk::AttachmentReference2<'a>>,
    resolves: Vec<vk::AttachmentReference2<'a>>,
    inputs: Vec<vk::AttachmentReference2<'a>>,
    depth_stencil: Option<vk::AttachmentReference2<'a>>,
}

impl<'a> RawReferences<'a> {
    /// `subpass`'s references, each taking one of `slots` to chain its
    /// stencil layout from.
    fn new(
        subpass: &SubpassDesc<'_>,
        mut slots: impl Iterator<Item = &'a mut vk::AttachmentReferenceStencilLayout<'static>>,
    ) -> Self {
        let mut list = |references: &[AttachmentReference]| -> Vec<_> {
            references
                .iter()
                .zip(slots.by_ref())
                .map(|(reference, slot)| raw_reference(reference, slot))
                .collect()
        };
        Self {
            colors: list(subpass.colors),
            resolves: list(subpass.resolves),
            inputs: list(subpass.inputs),
            depth_stencil: list(subpass.depth_stencil.as_slice()).pop(),
        }
    }
}

/// Creates the render pass `desc` describes.
///
/// # Safety
/// `desc` must have passed the render pass checks for `device`.
pub(super) unsafe fn create(
    device: &DeviceShared,
    desc: &RenderPassDesc<'_>,
) -> Result<vk::RenderPass, VulkanError> {
    let mut stencils = vec![Default::default(); desc.attachments.len()];
    let attachments: Vec<_> = desc
        .attachments
        .iter()
        .zip(&mut stencils)
        .map(|(attachment, slot)| raw_attachment(attachment, slot))
        .collect();
    let mut slots: Vec<Vec<_>> = desc
        .subpasses
        .iter()
        .map(|subpass| vec![Default::default(); references(subpass).count()])
        .collect();
    let used: Vec<_> = desc
        .subpasses
        .iter()
        .zip(&mut slots)
        .map(|(subpass, slots)| RawReferences::new(subpass, slots.iter_mut()))
        .collect();
    let subpasses: Vec<_> = desc
        .subpasses
        .iter()
        .zip(&used)
        .map(|(subpass, used)| raw_subpass(subpass, used))
        .collect();
    let mut barriers: Vec<_> = desc.dependencies.iter().map(raw_barrier).collect();
    let dependencies: Vec<_> = desc
        .dependencies
        .iter()
        .zip(&mut barriers)
        .map(|(dependency, barrier)| raw_dependency(dependency, barrier))
        .collect();
    let info = vk::RenderPassCreateInfo2::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&dependencies)
        .correlated_view_masks(desc.correlated_view_masks);
    // SAFETY: the caller checked the description, and every struct the info
    // points at is alive.
    unsafe { device.raw().create_render_pass2(&info, None) }.during("vkCreateRenderPass2")
}

fn raw_attachment<'a>(
    attachment: &AttachmentDesc,
    stencil: &'a mut vk::AttachmentDescriptionStencilLayout<'static>,
) -> vk::AttachmentDescription2<'a> {
    let flags = if attachment.may_alias {
        vk::AttachmentDescriptionFlags::MAY_ALIAS
    } else {
        vk::AttachmentDescriptionFlags::empty()
    };
    let raw = vk::AttachmentDescription2::default()
        .flags(flags)
        .format(attachment.format)
        .samples(attachment.samples)
        .load_op(attachment.load_op)
        .store_op(attachment.store_op)
        .stencil_load_op(attachment.stencil_load_op)
        .stencil_store_op(attachment.stencil_store_op)
        .initial_layout(attachment.initial_layout)
        .final_layout(attachment.final_layout);
    let Some((initial, last)) = attachment.stencil_layouts else {
        return raw;
    };
    stencil.stencil_initial_layout = initial;
    stencil.stencil_final_layout = last;
    raw.push_next(stencil)
}

fn raw_reference<'a>(
    reference: &AttachmentReference,
    stencil: &'a mut vk::AttachmentReferenceStencilLayout<'static>,
) -> vk::AttachmentReference2<'a> {
    let raw = vk::AttachmentReference2::default()
        .attachment(reference.attachment)
        .layout(reference.layout)
        .aspect_mask(reference.aspects);
    let Some(layout) = reference.stencil_layout else {
        return raw;
    };
    stencil.stencil_layout = layout;
    raw.push_next(stencil)
}

fn raw_subpass<'a>(
    subpass: &SubpassDesc<'a>,
    used: &'a RawReferences<'a>,
) -> vk::SubpassDescription2<'a> {
    let mut raw = vk::SubpassDescription2::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .view_mask(subpass.view_mask)
        .input_attachments(&used.inputs)
        .color_attachments(&used.colors)
        .preserve_attachments(subpass.preserve);
    if !used.resolves.is_empty() {
        raw = raw.resolve_attachments(&used.resolves);
    }
    if let Some(depth_stencil) = &used.depth_stencil {
        raw = raw.depth_stencil_attachment(depth_stencil);
    }
    raw
}

/// The stages and accesses of `dependency`, which override the older masks
/// of the struct it is chained to.
fn raw_barrier(dependency: &SubpassDependency) -> vk::MemoryBarrier2<'static> {
    vk::MemoryBarrier2::default()
        .src_stage_mask(dependency.src_stages)
        .src_access_mask(dependency.src_accesses)
        .dst_stage_mask(dependency.dst_stages)
        .dst_access_mask(dependency.dst_accesses)
}

fn raw_dependency<'a>(
    dependency: &SubpassDependency,
    barrier: &'a mut vk::MemoryBarrier2<'static>,
) -> vk::SubpassDependency2<'a> {
    vk::SubpassDependency2::default()
        .src_subpass(dependency.src_subpass)
        .dst_subpass(dependency.dst_subpass)
        .dependency_flags(dependency.flags)
        .view_offset(dependency.view_offset)
        .push_next(barrier)
}
