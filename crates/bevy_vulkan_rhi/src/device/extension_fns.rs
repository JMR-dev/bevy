//! Function tables for the device extensions this crate wraps.

use core::ffi::CStr;

use crate::instance::InstanceShared;

/// Loaded device-level functions of enabled extensions; `None` when an
/// extension isn't enabled. Later slices add a field per wrapped extension.
pub struct ExtensionFns {
    /// `VK_KHR_swapchain`, enabled only on presenting devices.
    pub(crate) swapchain: Option<ash::khr::swapchain::Device>,
    /// `VK_EXT_debug_utils`, an instance extension with device-level functions.
    pub(crate) debug_utils: Option<ash::ext::debug_utils::Device>,
    /// `VK_KHR_map_memory2`, used to map raw allocations when enabled.
    pub(crate) map_memory2: Option<ash::khr::map_memory2::Device>,
    /// `VK_EXT_host_image_copy`, for copies between host memory and images.
    pub(crate) host_image_copy: Option<ash::ext::host_image_copy::Device>,
    /// `VK_KHR_maintenance5`, for sized index buffers and area granularity.
    pub(crate) maintenance5: Option<ash::khr::maintenance5::Device>,
}

impl ExtensionFns {
    /// Loads the tables for the extensions in `enabled` and the instance's.
    pub(crate) fn load(
        instance: &InstanceShared,
        device: &ash::Device,
        enabled: &[&'static CStr],
    ) -> Self {
        let is_enabled = |name: &CStr| enabled.contains(&name);
        Self {
            swapchain: is_enabled(ash::khr::swapchain::NAME)
                .then(|| ash::khr::swapchain::Device::new(&instance.instance, device)),
            debug_utils: instance
                .has_debug_utils()
                .then(|| ash::ext::debug_utils::Device::new(&instance.instance, device)),
            map_memory2: is_enabled(ash::khr::map_memory2::NAME)
                .then(|| ash::khr::map_memory2::Device::new(&instance.instance, device)),
            host_image_copy: is_enabled(ash::ext::host_image_copy::NAME)
                .then(|| ash::ext::host_image_copy::Device::new(&instance.instance, device)),
            maintenance5: is_enabled(ash::khr::maintenance5::NAME)
                .then(|| ash::khr::maintenance5::Device::new(&instance.instance, device)),
        }
    }
}
