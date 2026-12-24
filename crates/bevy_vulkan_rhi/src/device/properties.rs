//! Reading property structs from the physical device.

use core::ffi::CStr;

use ash::vk;

use super::DeviceShared;

/// `T`, the property struct of `extension`, or `None` unless the device
/// has that extension enabled.
pub(crate) fn extension_properties<T>(device: &DeviceShared, extension: &CStr) -> Option<T>
where
    T: vk::ExtendsPhysicalDeviceProperties2 + Default,
{
    device
        .enabled_extensions()
        .contains(&extension)
        .then(|| read_properties(device))
}

/// `T`, a property struct of Vulkan 1.3 or of an extension the device has
/// enabled.
fn read_properties<T>(device: &DeviceShared) -> T
where
    T: vk::ExtendsPhysicalDeviceProperties2 + Default,
{
    let mut extended = T::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut extended);
    // SAFETY: the physical device belongs to the device's instance, and
    // callers name only structs it knows. Pushing one onto an empty chain
    // leaves its own `pNext` null, so it holds no link once `properties`
    // drops.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    extended
}

/// Which driver the device runs on, in the driver's own words.
#[cfg(unix)]
pub(crate) fn driver_properties(
    device: &DeviceShared,
) -> vk::PhysicalDeviceDriverProperties<'static> {
    read_properties(device)
}

/// The device's Vulkan 1.1 properties.
pub(crate) fn vulkan_1_1_properties(
    device: &DeviceShared,
) -> vk::PhysicalDeviceVulkan11Properties<'static> {
    read_properties(device)
}
