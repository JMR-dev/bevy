//! Sampler YCbCr conversions, for sampling multi-planar video formats.

use alloc::sync::Arc;

use ash::vk;

use super::cubic_rules::check_cubic;
use super::desc::SamplerError;
use super::limits::cubic_filtering;
use super::ycbcr_rules::check_conversion;
use crate::capabilities::feature_set::FeatureSet;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::image::all_features;
use crate::image::format::image_format_properties_with;

/// How to create a [`YcbcrConversion`].
#[derive(Clone, Copy, Debug)]
pub struct YcbcrConversionDesc<'a> {
    /// Debug name, for tools and validation messages.
    pub name: &'a str,
    /// The multi-planar format sampled.
    pub format: vk::Format,
    /// The color model to convert from.
    pub model: vk::SamplerYcbcrModelConversion,
    /// Full or narrow range encoding.
    pub range: vk::SamplerYcbcrRange,
    /// Swizzle applied before conversion.
    pub components: vk::ComponentMapping,
    /// Where downsampled chroma samples sit horizontally.
    pub x_chroma_offset: vk::ChromaLocation,
    /// Where downsampled chroma samples sit vertically.
    pub y_chroma_offset: vk::ChromaLocation,
    /// Filter for chroma reconstruction; samplers using the conversion must
    /// filter the same way.
    pub chroma_filter: vk::Filter,
    /// Whether to force explicit chroma reconstruction.
    pub force_explicit_reconstruction: bool,
}

impl<'a> YcbcrConversionDesc<'a> {
    /// BT.709, narrow range, midpoint chroma, linear filtering. Not every
    /// device offers those two for every format; see
    /// [`crate::image::format::format_features`].
    pub fn new(name: &'a str, format: vk::Format) -> Self {
        Self {
            name,
            format,
            model: vk::SamplerYcbcrModelConversion::YCBCR_709,
            range: vk::SamplerYcbcrRange::ITU_NARROW,
            components: vk::ComponentMapping::default(),
            x_chroma_offset: vk::ChromaLocation::MIDPOINT,
            y_chroma_offset: vk::ChromaLocation::MIDPOINT,
            chroma_filter: vk::Filter::LINEAR,
            force_explicit_reconstruction: false,
        }
    }
}

/// What a conversion was made from. Two with equal definitions are
/// interchangeable to Vulkan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct YcbcrDefinition {
    format: vk::Format,
    model: vk::SamplerYcbcrModelConversion,
    range: vk::SamplerYcbcrRange,
    components: [vk::ComponentSwizzle; 4],
    chroma_offsets: [vk::ChromaLocation; 2],
    chroma_filter: vk::Filter,
    force_explicit_reconstruction: bool,
}

impl YcbcrDefinition {
    fn new(desc: &YcbcrConversionDesc<'_>) -> Self {
        let vk::ComponentMapping { r, g, b, a } = desc.components;
        Self {
            format: desc.format,
            model: desc.model,
            range: desc.range,
            components: [r, g, b, a],
            chroma_offsets: [desc.x_chroma_offset, desc.y_chroma_offset],
            chroma_filter: desc.chroma_filter,
            force_explicit_reconstruction: desc.force_explicit_reconstruction,
        }
    }
}

/// A sampler YCbCr conversion. Samplers and views made with it retain it.
#[derive(Debug)]
pub struct YcbcrConversion {
    raw: vk::SamplerYcbcrConversion,
    definition: YcbcrDefinition,
    descriptor_count: u32,
    device: Arc<DeviceShared>,
}

impl YcbcrConversion {
    /// Creates a conversion; the `samplerYcbcrConversion` feature must be on,
    /// and the format must support the chroma locations and filter.
    pub fn new(
        device: &Arc<DeviceShared>,
        desc: &YcbcrConversionDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        if !ycbcr_enabled(device.enabled_features()) {
            return Err(SamplerError::FeatureNotEnabled("samplerYcbcrConversion").into());
        }
        check_cubic(&[desc.chroma_filter], false, cubic_filtering(device))?;
        check_conversion(desc, all_features(device, desc.format)?)?;
        let descriptor_count = descriptors_for(device, desc.format)?;
        let info = vk::SamplerYcbcrConversionCreateInfo::default()
            .format(desc.format)
            .ycbcr_model(desc.model)
            .ycbcr_range(desc.range)
            .components(desc.components)
            .x_chroma_offset(desc.x_chroma_offset)
            .y_chroma_offset(desc.y_chroma_offset)
            .chroma_filter(desc.chroma_filter)
            .force_explicit_reconstruction(desc.force_explicit_reconstruction);
        // SAFETY: the feature is enabled, and the format was checked to
        // support the conversion.
        let raw = unsafe { device.raw().create_sampler_ycbcr_conversion(&info, None) }
            .during("vkCreateSamplerYcbcrConversion")?;
        let conversion = Arc::new(Self {
            raw,
            definition: YcbcrDefinition::new(desc),
            descriptor_count,
            device: device.clone(),
        });
        // SAFETY: the conversion belongs to this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(conversion)
    }

    /// The `VkSamplerYcbcrConversion`.
    pub fn raw(&self) -> vk::SamplerYcbcrConversion {
        self.raw
    }

    /// The device it was made on.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// What it was made from.
    pub(crate) fn definition(&self) -> YcbcrDefinition {
        self.definition
    }

    /// How many descriptors of a pool each combined image sampler that
    /// converts takes.
    pub(crate) fn descriptor_count(&self) -> u32 {
        self.descriptor_count
    }

    /// The multi-planar format it converts.
    pub fn format(&self) -> vk::Format {
        self.definition.format
    }

    /// The chroma reconstruction filter.
    pub fn chroma_filter(&self) -> vk::Filter {
        self.definition.chroma_filter
    }
}

impl Drop for YcbcrConversion {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no sampler or view uses it.
        unsafe {
            self.device
                .raw()
                .destroy_sampler_ycbcr_conversion(self.raw, None);
        }
    }
}

/// The most descriptors `device` takes to sample an image of `format` through
/// a conversion, whatever the image's tiling.
fn descriptors_for(device: &DeviceShared, format: vk::Format) -> Result<u32, VulkanError> {
    let mut most = 1;
    for tiling in [vk::ImageTiling::OPTIMAL, vk::ImageTiling::LINEAR] {
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(tiling)
            .usage(vk::ImageUsageFlags::SAMPLED);
        let mut conversion = vk::SamplerYcbcrConversionImageFormatProperties::default();
        let supported = image_format_properties_with(device, &info, Some(&mut conversion))?;
        if supported.is_some() {
            most = most.max(conversion.combined_image_sampler_descriptor_count);
        }
    }
    Ok(most)
}

/// Whether `samplerYcbcrConversion` is on, through the Vulkan 1.1 struct or
/// the extension's own.
fn ycbcr_enabled(features: &FeatureSet) -> bool {
    let core = features
        .get::<vk::PhysicalDeviceVulkan11Features>()
        .is_some_and(|f| f.sampler_ycbcr_conversion == vk::TRUE);
    let extension = features
        .get::<vk::PhysicalDeviceSamplerYcbcrConversionFeatures>()
        .is_some_and(|f| f.sampler_ycbcr_conversion == vk::TRUE);
    core || extension
}
