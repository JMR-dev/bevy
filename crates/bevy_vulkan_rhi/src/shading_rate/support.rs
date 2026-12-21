//! What the device offers of fragment shading rates, and attachment info
//! for rendering with a shading rate image.

use alloc::vec::Vec;

use ash::vk;

use super::rules::{check_texel_size, ShadingRateError, ShadingRateSupport, TexelLimits};
use crate::device::{extension_properties, DeviceShared};
use crate::error::VulkanError;
use crate::image::ImageView;
use crate::two_call::enumerate;

/// A fragment size the device supports, and the sample counts it does so
/// at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportedShadingRate {
    /// Pixels one fragment covers.
    pub fragment_size: vk::Extent2D,
    /// Sample counts this size works with.
    pub sample_counts: vk::SampleCountFlags,
}

/// The device's fragment shading rate properties, or `None` unless the
/// extension is enabled.
fn properties(
    device: &DeviceShared,
) -> Option<vk::PhysicalDeviceFragmentShadingRatePropertiesKHR<'static>> {
    extension_properties(device, ash::khr::fragment_shading_rate::NAME)
}

/// The shading rate features `device` enables, and whether it combines
/// rates beyond keeping or replacing one.
pub(crate) fn shading_rate_support(device: &DeviceShared) -> ShadingRateSupport {
    let Some(features) = device
        .enabled_features()
        .get::<vk::PhysicalDeviceFragmentShadingRateFeaturesKHR>()
    else {
        return ShadingRateSupport::default();
    };
    let on = |value| value == vk::TRUE;
    ShadingRateSupport {
        pipeline: on(features.pipeline_fragment_shading_rate),
        primitive: on(features.primitive_fragment_shading_rate),
        attachment: on(features.attachment_fragment_shading_rate),
        non_trivial_combiners: properties(device)
            .is_some_and(|p| on(p.fragment_shading_rate_non_trivial_combiner_ops)),
    }
}

/// The device's limits on shading rate attachment texels, or `None`
/// unless the extension is enabled.
pub fn texel_limits(device: &DeviceShared) -> Option<TexelLimits> {
    let properties = properties(device)?;
    Some(TexelLimits {
        min: properties.min_fragment_shading_rate_attachment_texel_size,
        max: properties.max_fragment_shading_rate_attachment_texel_size,
        max_aspect_ratio: properties.max_fragment_shading_rate_attachment_texel_size_aspect_ratio,
    })
}

/// The fragment sizes the device supports, largest first, or `None`
/// unless the extension is enabled.
pub fn fragment_shading_rates(
    device: &DeviceShared,
) -> Result<Option<Vec<SupportedShadingRate>>, VulkanError> {
    let extension = ash::khr::fragment_shading_rate::NAME;
    if !device.enabled_extensions().contains(&extension) {
        return Ok(None);
    }
    let instance = &device.instance;
    let functions =
        ash::khr::fragment_shading_rate::Instance::new(&instance.entry, &instance.instance);
    let list = functions
        .fp()
        .get_physical_device_fragment_shading_rates_khr;
    let raw = enumerate(
        "vkGetPhysicalDeviceFragmentShadingRatesKHR",
        |count, rates: *mut vk::PhysicalDeviceFragmentShadingRateKHR<'static>| {
            // SAFETY: the physical device belongs to the instance the table
            // came from, and `rates` is null or holds `count` entries.
            unsafe { list(device.physical_device, count, rates) }
        },
    )?;
    let rates = raw
        .iter()
        .map(|rate| SupportedShadingRate {
            fragment_size: rate.fragment_size,
            sample_counts: rate.sample_counts,
        })
        .collect();
    Ok(Some(rates))
}

/// Attachment info naming `view` as the shading rate image of a
/// rendering, each texel covering `texel` pixels, in the layout
/// [`crate::barrier::Access::FragmentShadingRateAttachment`] leaves it in.
/// Chain it onto the rendering info, and retain the view. Needs
/// `attachmentFragmentShadingRate`.
pub fn shading_rate_attachment(
    view: &ImageView,
    texel: vk::Extent2D,
) -> Result<vk::RenderingFragmentShadingRateAttachmentInfoKHR<'static>, VulkanError> {
    let device = view.image().device();
    if !shading_rate_support(device).attachment {
        return Err(ShadingRateError::NotEnabled("attachmentFragmentShadingRate").into());
    }
    let usage = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    if !view.usage().contains(usage) {
        return Err(ShadingRateError::Invalid(
            "shading rate images have FRAGMENT_SHADING_RATE_ATTACHMENT usage",
        )
        .into());
    }
    let limits =
        texel_limits(device).ok_or(ShadingRateError::NotEnabled("VK_KHR_fragment_shading_rate"))?;
    check_texel_size(texel, &limits)?;
    Ok(vk::RenderingFragmentShadingRateAttachmentInfoKHR::default()
        .image_view(view.raw())
        .image_layout(vk::ImageLayout::FRAGMENT_SHADING_RATE_ATTACHMENT_OPTIMAL_KHR)
        .shading_rate_attachment_texel_size(texel))
}
