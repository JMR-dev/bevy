//! Asks a physical device which extensions and features it supports.

use alloc::ffi::CString;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::layer_extensions::{layer_device_extensions, merge_extensions};
use crate::capabilities::raw_features::RawFeatureChain;
use crate::capabilities::registry::feature_structs;
use crate::error::{VkResultExt, VulkanError};

/// What a physical device offers.
#[derive(Clone, Debug)]
pub struct DeviceSupport {
    /// The API version usable with it: the lower of the device's and the instance's.
    pub api_version: u32,
    /// The device extensions it reports.
    pub extensions: Vec<CString>,
    /// Every feature it reports, in each struct its API version or extensions define.
    pub features: FeatureSet,
}

impl DeviceSupport {
    /// The extension names as borrowed C strings.
    pub fn extension_names(&self) -> Vec<&CStr> {
        self.extensions.iter().map(CString::as_c_str).collect()
    }
}

/// Queries `physical`, which must come from `instance`, an instance created
/// for `instance_api_version` with `layers` enabled. The extensions include
/// those the layers provide.
pub(crate) fn query_device_support(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    instance_api_version: u32,
    layers: &[&CStr],
) -> Result<DeviceSupport, VulkanError> {
    // SAFETY: `physical` was enumerated from `instance`, which is alive.
    let properties = unsafe { instance.get_physical_device_properties(physical) };
    let api_version = properties.api_version.min(instance_api_version);
    // SAFETY: as above.
    let reported = unsafe { instance.enumerate_device_extension_properties(physical) }
        .during("vkEnumerateDeviceExtensionProperties")?;
    let mut extensions: Vec<CString> = reported
        .iter()
        .filter_map(|extension| extension.extension_name_as_c_str().ok())
        .map(CStr::to_owned)
        .collect();
    for layer in layers {
        merge_extensions(
            &mut extensions,
            layer_device_extensions(instance, physical, layer)?,
        );
    }
    let names: Vec<&CStr> = extensions.iter().map(CString::as_c_str).collect();
    let features = query_features(instance, physical, api_version, &names);
    Ok(DeviceSupport {
        api_version,
        extensions,
        features,
    })
}

fn query_features(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    api_version: u32,
    extensions: &[&CStr],
) -> FeatureSet {
    let queried: Vec<(vk::StructureType, Vec<vk::Bool32>)> = feature_structs()
        .filter(|info| info.is_provided(api_version, extensions))
        .map(|info| (info.s_type, alloc::vec![vk::FALSE; info.members.len()]))
        .collect();
    let mut chain =
        RawFeatureChain::new(queried.iter().map(|(s_type, bools)| (*s_type, &bools[..])));
    let mut features = vk::PhysicalDeviceFeatures2 {
        p_next: chain.head(),
        ..Default::default()
    };
    // SAFETY: every chained struct is defined by the device's API version or one
    // of its extensions, and the chain's buffers outlive the call.
    unsafe { instance.get_physical_device_features2(physical, &mut features) };
    FeatureSet::from_raw(features.features, chain.entries())
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use crate::test_support::test_device;

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn reads_the_baseline_features_without_validation_errors() {
        let Some(test) = test_device("reads_the_baseline_features_without_validation_errors")
        else {
            return;
        };
        let support = test.device.support();
        let vulkan13 = support
            .features
            .get::<vk::PhysicalDeviceVulkan13Features>()
            .unwrap();
        assert_eq!(vulkan13.dynamic_rendering, vk::TRUE);
        assert!(support.api_version >= vk::API_VERSION_1_3);
        assert!(!support.extensions.is_empty());
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn offers_the_validation_layers_device_extensions() {
        let Some(test) = test_device("offers_the_validation_layers_device_extensions") else {
            return;
        };
        assert!(test.validation_enabled());
        let names = test.device.support().extension_names();
        assert!(
            names.contains(&ash::ext::validation_cache::NAME),
            "{names:?}"
        );
        test.finish();
    }
}
