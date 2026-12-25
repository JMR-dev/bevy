//! The device limits and enabled features samplers depend on.

use ash::vk;

use super::cubic_rules::{check_cubic, CubicFiltering};
use super::desc::{SamplerError, SamplerLimits};
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;

/// How many samplers a device allows at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SamplerCounts {
    /// `maxSamplerAllocationCount`.
    pub samplers: u32,
    /// `maxCustomBorderColorSamplers`, or 0 without the extension.
    pub custom_border: u32,
}

/// The extensions with cubic filtering `device` has on.
pub(super) fn cubic_filtering(device: &DeviceShared) -> CubicFiltering {
    let enabled = device.enabled_extensions();
    CubicFiltering {
        ext: enabled.contains(&ash::ext::filter_cubic::NAME),
        img: enabled.contains(&ash::img::filter_cubic::NAME),
    }
}

/// Checks `device` has an extension on for `filter`, if it is cubic.
pub(crate) fn check_cubic_filter(
    device: &DeviceShared,
    filter: vk::Filter,
) -> Result<(), SamplerError> {
    check_cubic(&[filter], false, cubic_filtering(device))
}

/// Reads the limits and enabled features of `device` that samplers need.
pub(super) fn query(device: &DeviceShared) -> (SamplerLimits, SamplerCounts) {
    let mut custom = vk::PhysicalDeviceCustomBorderColorPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceProperties2::default();
    let custom_enabled = device
        .enabled_extensions()
        .contains(&ash::ext::custom_border_color::NAME);
    if custom_enabled {
        properties = properties.push_next(&mut custom);
    }
    // SAFETY: the physical device belongs to the device's instance, and the
    // chained struct is only added when its extension is enabled.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    let limits = properties.properties.limits;
    let features = device.enabled_features();
    let border = features.get::<vk::PhysicalDeviceCustomBorderColorFeaturesEXT>();
    let minmax = features.get::<vk::PhysicalDeviceVulkan12Features>();
    let sampler_limits = SamplerLimits {
        max_anisotropy: limits.max_sampler_anisotropy,
        max_lod_bias: limits.max_sampler_lod_bias,
        anisotropy: features.core().sampler_anisotropy == vk::TRUE,
        filter_minmax: minmax.is_some_and(|f| f.sampler_filter_minmax == vk::TRUE),
        custom_border_colors: border.is_some_and(|f| f.custom_border_colors == vk::TRUE),
        border_color_without_format: border
            .is_some_and(|f| f.custom_border_color_without_format == vk::TRUE),
        mirror_clamp_to_edge: features.has(Feature::SAMPLER_MIRROR_CLAMP_TO_EDGE),
        cubic_range_clamp: features.has(Feature::CUBIC_RANGE_CLAMP),
    };
    let counts = SamplerCounts {
        samplers: limits.max_sampler_allocation_count,
        custom_border: if custom_enabled {
            custom.max_custom_border_color_samplers
        } else {
            0
        },
    };
    (sampler_limits, counts)
}
