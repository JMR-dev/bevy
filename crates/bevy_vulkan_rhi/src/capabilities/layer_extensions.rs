//! Device extensions that enabled layers provide, such as the validation
//! layer's `VK_EXT_validation_cache`. ash's enumeration asks the driver
//! and implicit layers only.

use alloc::ffi::CString;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use crate::error::VulkanError;
use crate::two_call::enumerate;

/// The device extensions `layer` provides for `physical`.
pub(crate) fn layer_device_extensions(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    layer: &CStr,
) -> Result<Vec<CString>, VulkanError> {
    let list = instance.fp_v1_0().enumerate_device_extension_properties;
    let properties = enumerate("vkEnumerateDeviceExtensionProperties", |count, array| {
        // SAFETY: `physical` came from `instance`, `layer` is NUL-terminated,
        // and `array` is null or holds `count` entries.
        unsafe { list(physical, layer.as_ptr(), count, array) }
    })?;
    Ok(properties
        .iter()
        .filter_map(|extension: &vk::ExtensionProperties| extension.extension_name_as_c_str().ok())
        .map(CStr::to_owned)
        .collect())
}

/// Appends the names in `more` that `into` lacks, in order.
pub(crate) fn merge_extensions(into: &mut Vec<CString>, more: Vec<CString>) {
    for name in more {
        if !into.contains(&name) {
            into.push(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;

    use super::merge_extensions;

    fn names(list: &[&str]) -> Vec<CString> {
        list.iter()
            .map(|name| CString::new(*name).unwrap())
            .collect()
    }

    #[test]
    fn layer_extensions_join_the_drivers_once() {
        let mut driver = names(&["VK_KHR_swapchain", "VK_EXT_tooling_info"]);
        merge_extensions(
            &mut driver,
            names(&["VK_EXT_tooling_info", "VK_EXT_validation_cache"]),
        );
        assert_eq!(
            driver,
            names(&[
                "VK_KHR_swapchain",
                "VK_EXT_tooling_info",
                "VK_EXT_validation_cache"
            ])
        );
    }
}
