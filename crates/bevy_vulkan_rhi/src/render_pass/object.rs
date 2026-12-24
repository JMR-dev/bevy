//! Render pass and framebuffer handles, checked before they are made and
//! destroyed when their last `Arc` drops.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::attachment_rules::check_attachment_features;
use super::dependency_rules::check_dependencies;
use super::framebuffer_rules::{
    check_framebuffer, FramebufferLimits, PassTargets, TargetSize, ViewFacts, ViewPlace,
};
use super::rules::{check_render_pass, clears_needed, count, RenderPassLimits, SubpassTargets};
use super::shape::PassShape;
use super::{raw, AttachmentDesc, RenderPassDesc, RenderPassError, SampleMixing};
use crate::device::{vulkan_1_1_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::image::format::image_format_properties;
use crate::image::{aspects, ImageView};

/// A render pass: its subpasses, their attachments and dependencies.
#[derive(Debug)]
pub struct RenderPass {
    raw: vk::RenderPass,
    targets: PassTargets,
    subpasses: Vec<SubpassTargets>,
    shape: PassShape,
    clears: u32,
    device: Arc<DeviceShared>,
}

impl RenderPass {
    /// Checks `desc` against the device, then makes the render pass.
    pub fn new(
        device: &Arc<DeviceShared>,
        desc: &RenderPassDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        check_render_pass(desc, &render_pass_limits(device))?;
        check_attachment_features(desc, |name| device.enabled_features().is_on(name))?;
        check_dependencies(desc.dependencies, desc.subpasses, |name| {
            device.has_enabled(name)
        })?;
        for attachment in desc.attachments {
            check_samples(device, attachment)?;
        }
        // SAFETY: the description passed the render pass checks.
        let raw = unsafe { raw::create(device, desc) }?;
        let render_pass = Arc::new(Self {
            raw,
            targets: PassTargets::of(desc),
            subpasses: desc
                .subpasses
                .iter()
                .map(|subpass| SubpassTargets::of(subpass, desc.attachments))
                .collect(),
            shape: PassShape::of(desc),
            clears: clears_needed(desc.attachments),
            device: device.clone(),
        });
        // SAFETY: the handle was just made on this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(render_pass)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::RenderPass {
        self.raw
    }

    /// The device it was made on.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Whether pipelines and framebuffers made for one of the two passes work in
    /// the other. That takes the same subpasses, with attachments of the same
    /// formats and sample counts.
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        self.shape == other.shape
    }

    /// How many subpasses the pass has.
    pub fn subpass_count(&self) -> u32 {
        count(self.subpasses.len())
    }

    /// What each subpass's pipelines draw into.
    pub(crate) fn subpass_targets(&self) -> &[SubpassTargets] {
        &self.subpasses
    }

    /// How many views each subpass renders; 0 without multiview.
    pub(crate) fn subpass_views(&self) -> Vec<u32> {
        self.subpasses
            .iter()
            .map(|subpass| subpass.view_mask.count_ones())
            .collect()
    }

    /// How many clear values beginning the pass takes.
    pub fn clear_count(&self) -> u32 {
        self.clears
    }
}

impl Drop for RenderPass {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no framebuffer or list uses it.
        unsafe { self.device.raw().destroy_render_pass(self.raw, None) };
    }
}

/// The image views a render pass renders into. It keeps them, and the
/// render pass, alive.
#[derive(Debug)]
pub struct Framebuffer {
    raw: vk::Framebuffer,
    extent: vk::Extent2D,
    render_pass: Arc<RenderPass>,
    _views: Vec<Arc<ImageView>>,
}

impl Framebuffer {
    /// A framebuffer of `extent` and `layers` for `render_pass`, with one
    /// view per attachment in attachment order. Each is at least that
    /// large, covers one mip level without a swizzle, and has its
    /// attachment's format, sample count and uses. Views that share texels
    /// need [`AttachmentDesc::may_alias`] on their attachments.
    pub fn new(
        render_pass: &Arc<RenderPass>,
        name: &str,
        views: &[&Arc<ImageView>],
        extent: vk::Extent2D,
        layers: u32,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = &render_pass.device;
        for view in views {
            let refusal = RenderPassError::Invalid("an image view is from another device");
            device.require_same(view.image().device(), refusal)?;
        }
        let limits = device.limits();
        let limits = FramebufferLimits {
            max_width: limits.max_framebuffer_width,
            max_height: limits.max_framebuffer_height,
            max_layers: limits.max_framebuffer_layers,
        };
        let raw_views: Vec<vk::ImageView> = views.iter().map(|view| view.raw()).collect();
        let facts: Vec<ViewFacts> = views.iter().map(|view| view_facts(view)).collect();
        let size = TargetSize { extent, layers };
        check_framebuffer(&render_pass.targets, &facts, size, &limits)?;
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(render_pass.raw)
            .attachments(&raw_views)
            .width(extent.width)
            .height(extent.height)
            .layers(layers);
        // SAFETY: the views are alive and one per attachment, like what the
        // pass needs, and the size is within theirs and the device's limits.
        let raw = unsafe { device.raw().create_framebuffer(&info, None) }
            .during("vkCreateFramebuffer")?;
        let framebuffer = Arc::new(Self {
            raw,
            extent,
            render_pass: render_pass.clone(),
            _views: views.iter().map(|&view| view.clone()).collect(),
        });
        // SAFETY: the handle was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(framebuffer)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::Framebuffer {
        self.raw
    }

    /// Its width and height, which render areas stay inside.
    pub fn extent(&self) -> vk::Extent2D {
        self.extent
    }

    /// The render pass the framebuffer was made for.
    pub fn render_pass(&self) -> &Arc<RenderPass> {
        &self.render_pass
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list uses it.
        unsafe {
            self.render_pass
                .device
                .raw()
                .destroy_framebuffer(self.raw, None);
        }
    }
}

fn view_facts(view: &ImageView) -> ViewFacts {
    let vk::Extent3D { width, height, .. } = view.extent();
    let range = view.range();
    let planes = vk::ImageAspectFlags::PLANE_0
        | vk::ImageAspectFlags::PLANE_1
        | vk::ImageAspectFlags::PLANE_2;
    ViewFacts {
        place: ViewPlace {
            image: view.image().raw(),
            planes: range.aspect_mask & planes,
            mip_level: range.base_mip_level,
            first_layer: range.base_array_layer,
        },
        size: TargetSize {
            extent: vk::Extent2D { width, height },
            layers: view.layer_count(),
        },
        format: view.format(),
        samples: view.image().samples(),
        usage: view.usage(),
        mip_levels: view.level_count(),
        identity_swizzle: view.has_identity_swizzle(),
        view_type: view.view_type(),
        image_type: view.image().image_type(),
    }
}

/// Checks `attachment` has one sample count, which images of its format
/// can have.
fn check_samples(device: &DeviceShared, attachment: &AttachmentDesc) -> Result<(), VulkanError> {
    let samples = attachment.samples;
    let one_count = samples.as_raw().count_ones() == 1;
    if one_count && attachment_samples(device, attachment.format)?.contains(samples) {
        Ok(())
    } else {
        Err(RenderPassError::Invalid("an attachment has one sample count its format allows").into())
    }
}

/// The sample counts an attachment of `format` can have, with linear or
/// optimal tiling.
fn attachment_samples(
    device: &DeviceShared,
    format: vk::Format,
) -> Result<vk::SampleCountFlags, VulkanError> {
    let usage = if aspects(format) == vk::ImageAspectFlags::COLOR {
        vk::ImageUsageFlags::COLOR_ATTACHMENT
    } else {
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
    };
    let mut samples = vk::SampleCountFlags::empty();
    for tiling in [vk::ImageTiling::OPTIMAL, vk::ImageTiling::LINEAR] {
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(tiling)
            .usage(usage);
        if let Some(limits) = image_format_properties(device, &info)? {
            samples |= limits.sample_counts;
        }
    }
    Ok(samples)
}

/// The device's render pass limits.
fn render_pass_limits(device: &DeviceShared) -> RenderPassLimits {
    RenderPassLimits {
        max_color_attachments: device.limits().max_color_attachments,
        max_input_attachments: device.limits().max_per_stage_descriptor_input_attachments,
        multiview: device.enabled_features().is_on("multiview"),
        max_views: vulkan_1_1_properties(device).max_multiview_view_count,
        mixing: SampleMixing::of(|name| device.has_enabled(name)),
        mixed_colors: device
            .enabled_features()
            .is_on("multisampledRenderToSingleSampled"),
    }
}
