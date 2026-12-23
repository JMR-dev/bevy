//! Reading an extension's property struct from the physical device.

use core::ffi::CStr;

use ash::vk;

use super::DeviceShared;

/// `T`, the property struct of `extension`, or `None` unless the device
/// has that extension enabled.
pub(crate) fn extension_properties<T>(device: &DeviceShared, extension: &CStr) -> Option<T>
where
    T: vk::ExtendsPhysicalDeviceProperties2 + Default,
{
    if !device.enabled_extensions().contains(&extension) {
        return None;
    }
    let mut extended = T::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut extended);
    // SAFETY: the physical device belongs to the device's instance, and the
    // struct is chained only when its extension is enabled. Pushing it onto
    // an empty chain leaves its own `pNext` null, so it holds no link once
    // `properties` drops.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    Some(extended)
}

/// The device's Vulkan 1.1 properties.
pub(crate) fn vulkan_1_1_properties(
    device: &DeviceShared,
) -> vk::PhysicalDeviceVulkan11Properties<'static> {
    let mut core = vk::PhysicalDeviceVulkan11Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut core);
    // SAFETY: the physical device belongs to the device's instance, and
    // supports Vulkan 1.3, so it knows the struct. The struct's own `pNext`
    // stays null, as in `extension_properties`.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    core
}
