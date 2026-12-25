//! Physical device queries for custom sample locations and for mixing
//! sample counts with a coverage reduction mode.

use alloc::vec::Vec;

use ash::vk;

use super::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One way to mix sample counts that the device supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixedSamples {
    /// How coverage reduces to color samples.
    pub coverage_reduction_mode: vk::CoverageReductionModeNV,
    /// The rasterization sample count.
    pub rasterization_samples: vk::SampleCountFlags,
    /// The depth and stencil sample counts allowed.
    pub depth_stencil_samples: vk::SampleCountFlags,
    /// The color sample counts allowed.
    pub color_samples: vk::SampleCountFlags,
}

/// Whether `samples` is exactly one of the sample counts Vulkan defines.
pub(crate) fn is_one_sample_count(samples: vk::SampleCountFlags) -> bool {
    let largest = vk::SampleCountFlags::TYPE_64;
    samples.as_raw().is_power_of_two() && samples.as_raw() <= largest.as_raw()
}

/// The largest sample location grid for `samples`, or `None` unless that is
/// one sample count and `VK_EXT_sample_locations` is enabled.
pub fn sample_location_grid(
    device: &DeviceShared,
    samples: vk::SampleCountFlags,
) -> Option<vk::Extent2D> {
    device.extension_fns.sample_locations.as_ref()?;
    if !is_one_sample_count(samples) {
        return None;
    }
    let instance = &device.instance;
    let functions = ash::ext::sample_locations::Instance::new(&instance.entry, &instance.instance);
    let mut properties = vk::MultisamplePropertiesEXT::default();
    // SAFETY: the physical device belongs to the instance the table came
    // from, the extension is enabled and `samples` is one sample count.
    unsafe {
        functions.get_physical_device_multisample_properties(
            device.physical_device,
            samples,
            &mut properties,
        );
    }
    Some(properties.max_sample_location_grid_size)
}

/// The sample count mixes the device supports, or `None` unless
/// `VK_NV_coverage_reduction_mode` is enabled.
pub fn mixed_samples(device: &DeviceShared) -> Result<Option<Vec<MixedSamples>>, VulkanError> {
    let enabled = ash::nv::coverage_reduction_mode::NAME;
    if !device.enabled_extensions().contains(&enabled) {
        return Ok(None);
    }
    let instance = &device.instance;
    let functions =
        ash::nv::coverage_reduction_mode::Instance::new(&instance.entry, &instance.instance);
    let call = "vkGetPhysicalDeviceSupportedFramebufferMixedSamplesCombinationsNV";
    // SAFETY: the physical device belongs to the instance the table came
    // from, and the extension is enabled.
    let count = unsafe {
        functions.get_physical_device_supported_framebuffer_mixed_samples_combinations_len(
            device.physical_device,
        )
    }
    .during(call)?;
    let mut raw = vec![vk::FramebufferMixedSamplesCombinationNV::default(); count];
    // SAFETY: as above; `raw` holds the count the driver reported.
    unsafe {
        functions.get_physical_device_supported_framebuffer_mixed_samples_combinations(
            device.physical_device,
            &mut raw,
        )
    }
    .during(call)?;
    Ok(Some(raw.iter().map(MixedSamples::from_raw).collect()))
}

impl MixedSamples {
    fn from_raw(raw: &vk::FramebufferMixedSamplesCombinationNV<'_>) -> Self {
        Self {
            coverage_reduction_mode: raw.coverage_reduction_mode,
            rasterization_samples: raw.rasterization_samples,
            depth_stencil_samples: raw.depth_stencil_samples,
            color_samples: raw.color_samples,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_count_is_one_defined_bit() {
        for shift in 0..7 {
            let samples = vk::SampleCountFlags::from_raw(1 << shift);
            assert!(is_one_sample_count(samples), "{samples:?}");
        }
        for samples in [
            vk::SampleCountFlags::empty(),
            vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4,
            vk::SampleCountFlags::from_raw(1 << 7),
        ] {
            assert!(!is_one_sample_count(samples), "{samples:?}");
        }
    }
}
