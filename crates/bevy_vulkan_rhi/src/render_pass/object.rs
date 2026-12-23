//! Render pass and framebuffer handles, checked before they are made and
//! destroyed when their last `Arc` drops.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::attachment_rules::check_attachment_features;
use super::rules::{
    check_framebuffer, check_render_pass, clears_needed, count, layers_viewed, FramebufferLimits,
    PassTargets, RenderPassLimits, TargetSize,
};
use super::{RenderPassDesc, RenderPassError};
use crate::device::{read_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::image::format::image_format_properties;
use crate::image::{aspects, ImageView};

/// A render pass: its subpasses, their attachments and dependencies.
#[derive(Debug)]
pub struct RenderPass {
    raw: vk::RenderPass,
    targets: PassTargets,
    subpass_colors: Vec<u32>,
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
        for attachment in desc.attachments {
            check_samples(device, attachment)?;
        }
        let subpasses: Vec<vk::SubpassDescription2<'_>> = desc
            .subpasses
            .iter()
            .map(|subpass| {
                let mut raw = vk::SubpassDescription2::default()
                    .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
                    .view_mask(subpass.view_mask)
                    .input_attachments(subpass.inputs)
                    .color_attachments(subpass.colors)
                    .preserve_attachments(subpass.preserve);
                if !subpass.resolves.is_empty() {
                    raw = raw.resolve_attachments(subpass.resolves);
                }
                if let Some(depth_stencil) = subpass.depth_stencil.as_ref() {
                    raw = raw.depth_stencil_attachment(depth_stencil);
                }
                raw
            })
            .collect();
        let info = vk::RenderPassCreateInfo2::default()
            .attachments(desc.attachments)
            .subpasses(&subpasses)
            .dependencies(desc.dependencies)
            .correlated_view_masks(desc.correlated_view_masks);
        // SAFETY: the description passed the render pass checks.
        let raw = unsafe { device.raw().create_render_pass2(&info, None) }
            .during("vkCreateRenderPass2")?;
        let render_pass = Arc::new(Self {
            raw,
            targets: PassTargets {
                attachments: count(desc.attachments.len()),
                layers_viewed: layers_viewed(desc.subpasses),
            },
            subpass_colors: desc
                .subpasses
                .iter()
                .map(|s| count(s.colors.len()))
                .collect(),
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

    /// How many subpasses the pass has.
    pub fn subpass_count(&self) -> u32 {
        count(self.subpass_colors.len())
    }

    /// How many color attachments each subpass has.
    pub(crate) fn subpass_colors(&self) -> &[u32] {
        &self.subpass_colors
    }

    /// Whether its subpasses render with multiview; all do or none does.
    pub(crate) fn is_multiview(&self) -> bool {
        self.targets.layers_viewed > 0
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
    render_pass: Arc<RenderPass>,
    _views: Vec<Arc<ImageView>>,
}

impl Framebuffer {
    /// A framebuffer of `extent` and `layers` for `render_pass`, with one
    /// view per attachment in attachment order, each at least that large.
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
        let sizes: Vec<TargetSize> = views.iter().map(|view| view_size(view)).collect();
        let size = TargetSize { extent, layers };
        check_framebuffer(render_pass.targets, &sizes, size, &limits)?;
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(render_pass.raw)
            .attachments(&raw_views)
            .width(extent.width)
            .height(extent.height)
            .layers(layers);
        // SAFETY: the views are alive and one per attachment, and the size
        // is within theirs and the device's limits.
        let raw = unsafe { device.raw().create_framebuffer(&info, None) }
            .during("vkCreateFramebuffer")?;
        let framebuffer = Arc::new(Self {
            raw,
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

fn view_size(view: &ImageView) -> TargetSize {
    let vk::Extent3D { width, height, .. } = view.extent();
    TargetSize {
        extent: vk::Extent2D { width, height },
        layers: view.layer_count(),
    }
}

/// Checks `attachment` has one sample count, which images of its format
/// can have. An `UNDEFINED` format, external, has none to ask about.
fn check_samples(
    device: &DeviceShared,
    attachment: &vk::AttachmentDescription2<'_>,
) -> Result<(), VulkanError> {
    if attachment.format == vk::Format::UNDEFINED {
        return Ok(());
    }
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
        multiview: device
            .enabled_features()
            .get::<vk::PhysicalDeviceVulkan11Features>()
            .is_some_and(|features| features.multiview == vk::TRUE),
        max_views: read_properties::<vk::PhysicalDeviceVulkan11Properties>(device)
            .max_multiview_view_count,
    }
}
