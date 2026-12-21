//! What the device enables and supports of NVIDIA's shading rate image
//! and enum rates.

use ash::vk;

use super::nv_rules::{EnumRateSupport, ImageRateSupport};
use crate::device::{extension_properties, DeviceShared};

fn image_properties(
    device: &DeviceShared,
) -> Option<vk::PhysicalDeviceShadingRateImagePropertiesNV<'static>> {
    extension_properties(device, ash::nv::shading_rate_image::NAME)
}

/// The shading rate image features `device` enables, and its palette and
/// coarse sample limits.
pub(crate) fn image_rate_support(device: &DeviceShared) -> ImageRateSupport {
    let features = device
        .enabled_features()
        .get::<vk::PhysicalDeviceShadingRateImageFeaturesNV>()
        .unwrap_or_default();
    let properties = image_properties(device).unwrap_or_default();
    ImageRateSupport {
        shading_rate_image: features.shading_rate_image == vk::TRUE,
        coarse_sample_order: features.shading_rate_coarse_sample_order == vk::TRUE,
        palette_size: properties.shading_rate_palette_size,
        max_coarse_samples: properties.shading_rate_max_coarse_samples,
    }
}

/// The enum rate features `device` enables, and how many invocations a
/// pixel may take.
pub(crate) fn enum_rate_support(device: &DeviceShared) -> EnumRateSupport {
    let features = device
        .enabled_features()
        .get::<vk::PhysicalDeviceFragmentShadingRateEnumsFeaturesNV>()
        .unwrap_or_default();
    let properties = extension_properties::<
        vk::PhysicalDeviceFragmentShadingRateEnumsPropertiesNV<'static>,
    >(device, ash::nv::fragment_shading_rate_enums::NAME)
    .unwrap_or_default();
    EnumRateSupport {
        enums: features.fragment_shading_rate_enums == vk::TRUE,
        supersample: features.supersample_fragment_shading_rates == vk::TRUE,
        no_invocations: features.no_invocation_fragment_shading_rates == vk::TRUE,
        max_invocations: properties.max_fragment_shading_rate_invocation_count,
    }
}

/// The pixels each texel of a shading rate image covers, or `None` unless
/// `VK_NV_shading_rate_image` is enabled.
pub fn shading_rate_texel_size(device: &DeviceShared) -> Option<vk::Extent2D> {
    image_properties(device).map(|properties| properties.shading_rate_texel_size)
}
