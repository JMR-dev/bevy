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
pub(crate) fn read_properties<T>(device: &DeviceShared) -> T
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
