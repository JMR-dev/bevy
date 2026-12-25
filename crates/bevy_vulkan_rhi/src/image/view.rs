//! Image views, which keep their image alive.

use alloc::sync::Arc;

use ash::vk;

use super::view_rules::{
    check_conversion, check_rate_view, check_view, check_view_features, viewed_extent,
    ConvertedView, ViewSupport,
};
use super::{full_range, Image, ImageError};
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::sampler::YcbcrConversion;

/// How to create an [`ImageView`].
#[derive(Clone, Copy, Debug)]
pub struct ImageViewDesc<'a> {
    /// Debug name, for tools and validation messages.
    pub name: &'a str,
    /// 1D, 2D, 3D, cube, or an array of these.
    pub view_type: vk::ImageViewType,
    /// Format to view the texels as; the image's unless it is `MUTABLE_FORMAT`.
    /// Then it must be compatible with the image's, or with the plane's for a
    /// view of one plane, and one of the image's view formats if it lists
    /// any. A `BLOCK_TEXEL_VIEW_COMPATIBLE` image also takes an uncompressed
    /// format with texels as large as the image's blocks, for a view of one
    /// level, and of one layer unless `maintenance6` is on and the device's
    /// `blockTexelViewCompatibleMultipleLayers` allows more.
    pub format: vk::Format,
    /// Swizzle applied when reading.
    pub components: vk::ComponentMapping,
    /// Mip levels, layers and aspects the view covers.
    pub range: vk::ImageSubresourceRange,
    /// A subset of the image's usage the view is limited to.
    pub usage: Option<vk::ImageUsageFlags>,
    /// The YCbCr conversion to sample through; the view retains it.
    pub ycbcr: Option<&'a Arc<YcbcrConversion>>,
}

impl ImageViewDesc<'static> {
    /// A view of every mip level, layer and aspect of `image`, in its format.
    pub fn whole(image: &Image, view_type: vk::ImageViewType) -> Self {
        Self {
            name: "view",
            view_type,
            format: image.format(),
            components: vk::ComponentMapping::default(),
            range: full_range(image),
            usage: None,
            ycbcr: None,
        }
    }
}

/// A view of an image, holding the image alive.
#[derive(Debug)]
pub struct ImageView {
    raw: vk::ImageView,
    view_type: vk::ImageViewType,
    format: vk::Format,
    identity_swizzle: bool,
    range: vk::ImageSubresourceRange,
    usage: vk::ImageUsageFlags,
    image: Arc<Image>,
    ycbcr: Option<Arc<YcbcrConversion>>,
}

impl ImageView {
    /// Checks `desc` against `image`, then creates the view.
    pub fn new(image: &Arc<Image>, desc: &ImageViewDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        let device = image.device();
        let support = ViewSupport {
            cube_arrays: device.enabled_features().is_on("imageCubeArray"),
            block_layers: views_block_layers(device),
        };
        check_view(&image.facts(), desc, support)?;
        let nvidia_rates = device.enabled_features().is_on("shadingRateImage");
        check_rate_view(&image.facts(), desc, layered_rates(device), nvidia_rates)?;
        check_features(image, desc)?;
        let converted = ConvertedView {
            format: desc.format,
            usage: desc.usage.unwrap_or(image.usage()),
            identity_swizzle: is_identity(desc.components),
            conversion: desc.ycbcr.map(|ycbcr| ycbcr.format()),
        };
        let plain_rgba10x6 = device
            .enabled_features()
            .is_on("formatRgba10x6WithoutYCbCrSampler");
        check_conversion(&converted, plain_rgba10x6)?;
        let mut usage = vk::ImageViewUsageCreateInfo::default();
        let mut info = vk::ImageViewCreateInfo::default()
            .image(image.raw())
            .view_type(desc.view_type)
            .format(desc.format)
            .components(desc.components)
            .subresource_range(desc.range);
        if let Some(flags) = desc.usage {
            usage = usage.usage(flags);
            info = info.push_next(&mut usage);
        }
        let mut conversion = vk::SamplerYcbcrConversionInfo::default();
        if let Some(ycbcr) = desc.ycbcr {
            let refusal = ImageError::Invalid("the conversion is from another device");
            device.require_same(ycbcr.device(), refusal)?;
            conversion = conversion.conversion(ycbcr.raw());
            info = info.push_next(&mut conversion);
        }
        // SAFETY: the image is alive and belongs to this device, and the
        // view's type, range, format and usage fit it.
        let raw =
            unsafe { device.raw().create_image_view(&info, None) }.during("vkCreateImageView")?;
        let view = Arc::new(Self {
            raw,
            view_type: desc.view_type,
            format: desc.format,
            identity_swizzle: is_identity(desc.components),
            range: desc.range,
            usage: desc.usage.unwrap_or(image.usage()),
            image: image.clone(),
            ycbcr: desc.ycbcr.cloned(),
        });
        // SAFETY: the view belongs to this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(view)
    }

    /// The `VkImageView`.
    pub fn raw(&self) -> vk::ImageView {
        self.raw
    }

    /// The viewed image.
    pub fn image(&self) -> &Arc<Image> {
        &self.image
    }

    /// The view type.
    pub fn view_type(&self) -> vk::ImageViewType {
        self.view_type
    }

    /// The format the view reads texels as.
    pub fn format(&self) -> vk::Format {
        self.format
    }

    /// The YCbCr conversion the view samples through, if any.
    pub fn ycbcr(&self) -> Option<&Arc<YcbcrConversion>> {
        self.ycbcr.as_ref()
    }

    /// The usage the view allows: its own limit, or else its image's.
    pub fn usage(&self) -> vk::ImageUsageFlags {
        self.usage
    }

    /// The subresources the view covers.
    pub fn range(&self) -> vk::ImageSubresourceRange {
        self.range
    }

    /// Whether the view reads every component as itself.
    pub(crate) fn has_identity_swizzle(&self) -> bool {
        self.identity_swizzle
    }

    /// The size of the first mip level the view covers, in the texels the view
    /// reads.
    pub(crate) fn extent(&self) -> vk::Extent3D {
        viewed_extent(&self.image.facts(), self.format, &self.range)
    }

    /// How many mip levels the view covers.
    pub(crate) fn level_count(&self) -> u32 {
        if self.range.level_count != vk::REMAINING_MIP_LEVELS {
            return self.range.level_count;
        }
        let levels = self.image.mip_levels();
        levels.saturating_sub(self.range.base_mip_level)
    }

    /// How many layers the view covers, or depth slices of a 3D image.
    pub(crate) fn layer_count(&self) -> u32 {
        if self.range.layer_count != vk::REMAINING_ARRAY_LAYERS {
            return self.range.layer_count;
        }
        let layers = if self.image.image_type() == vk::ImageType::TYPE_3D {
            self.extent().depth
        } else {
            self.image.array_layers()
        };
        layers.saturating_sub(self.range.base_array_layer)
    }
}

/// Checks the format of `desc` can do what the view is for. If it is the image's
/// own, making the image has shown that, unless the image's usage goes beyond it.
fn check_features(image: &Image, desc: &ImageViewDesc<'_>) -> Result<(), VulkanError> {
    let extended = image.flags().contains(vk::ImageCreateFlags::EXTENDED_USAGE);
    if desc.format == image.format() && !extended {
        return Ok(());
    }
    let features = image.features_viewed_as(desc.format)?;
    check_view_features(desc.usage.unwrap_or(image.usage()), features)?;
    Ok(())
}

/// Whether `device`'s shading rate attachments can have several layers.
/// Only `VK_KHR_fragment_shading_rate` limits them.
fn layered_rates(device: &DeviceShared) -> bool {
    let properties: Option<vk::PhysicalDeviceFragmentShadingRatePropertiesKHR<'_>> =
        extension_properties(device, ash::khr::fragment_shading_rate::NAME);
    properties.is_none_or(|rates| rates.layered_shading_rate_attachments == vk::TRUE)
}

/// Whether `device` can view several layers of compressed blocks as texels.
fn views_block_layers(device: &DeviceShared) -> bool {
    let properties: Option<vk::PhysicalDeviceMaintenance6PropertiesKHR<'_>> =
        extension_properties(device, ash::khr::maintenance6::NAME);
    properties.is_some_and(|found| found.block_texel_view_compatible_multiple_layers == vk::TRUE)
}

/// Whether `components` reads every component as itself.
fn is_identity(components: vk::ComponentMapping) -> bool {
    use vk::ComponentSwizzle as S;
    let vk::ComponentMapping { r, g, b, a } = components;
    [(r, S::R), (g, S::G), (b, S::B), (a, S::A)]
        .iter()
        .all(|&(read, own)| read == S::IDENTITY || read == own)
}

impl Drop for ImageView {
    fn drop(&mut self) {
        let device = self.image.device();
        // SAFETY: the last `Arc` is gone, so no list or descriptor uses the
        // view; the image outlives it through the field.
        unsafe { device.raw().destroy_image_view(self.raw, None) };
    }
}
