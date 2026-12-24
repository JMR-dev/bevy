//! What the instance's device groups are and how a group presents.

use alloc::vec::Vec;

use ash::vk;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;
use crate::surface::WindowSurface;
use crate::two_call::enumerate;

/// Physical devices that can make one logical device together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceGroup {
    /// The group's physical devices.
    pub devices: Vec<vk::PhysicalDevice>,
    /// Whether an allocation may be made on only some of the devices.
    pub subset_allocation: bool,
}

/// How a device group presents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupPresentCapabilities {
    /// For each device that presents, the devices whose images it can
    /// present, as a mask; zero for devices that don't present.
    pub present_masks: [u32; vk::MAX_DEVICE_GROUP_SIZE],
    /// The ways the group can present.
    pub modes: vk::DeviceGroupPresentModeFlagsKHR,
}

/// The instance's device groups. Every physical device is in one.
pub fn physical_device_groups(
    instance: &InstanceShared,
) -> Result<Vec<PhysicalDeviceGroup>, VulkanError> {
    let raw = &instance.instance;
    let groups = enumerate("vkEnumeratePhysicalDeviceGroups", |count, groups| {
        // SAFETY: `groups` is null or has room for `count` entries.
        unsafe { (raw.fp_v1_1().enumerate_physical_device_groups)(raw.handle(), count, groups) }
    })?;
    Ok(groups
        .iter()
        .map(|group| PhysicalDeviceGroup {
            devices: group.physical_devices[..group.physical_device_count as usize].to_vec(),
            subset_allocation: group.subset_allocation == vk::TRUE,
        })
        .collect())
}

/// How the device's group presents. Needs `VK_KHR_swapchain`.
pub fn present_capabilities(
    device: &DeviceShared,
) -> Result<GroupPresentCapabilities, VulkanError> {
    let swapchain = device.swapchain_fn()?;
    let mut capabilities = vk::DeviceGroupPresentCapabilitiesKHR::default();
    // SAFETY: the swapchain functions belong to this device.
    unsafe { swapchain.get_device_group_present_capabilities(&mut capabilities) }
        .during("vkGetDeviceGroupPresentCapabilitiesKHR")?;
    Ok(GroupPresentCapabilities {
        present_masks: capabilities.present_mask,
        modes: capabilities.modes,
    })
}

/// The ways the device's group can present to `surface`. Needs
/// `VK_KHR_swapchain`.
pub fn surface_present_modes(
    device: &DeviceShared,
    surface: &WindowSurface,
) -> Result<vk::DeviceGroupPresentModeFlagsKHR, VulkanError> {
    let swapchain = device.swapchain_fn()?;
    device.ensure_can_present_to(surface)?;
    let _exclusive = surface.exclusive();
    // SAFETY: the device can present to the surface.
    unsafe { swapchain.get_device_group_surface_present_modes(surface.raw()) }
        .during("vkGetDeviceGroupSurfacePresentModesKHR")
}

/// The areas of `surface` the device's physical device presents to.
/// Needs `VK_KHR_swapchain`.
pub fn present_rectangles(
    device: &DeviceShared,
    surface: &WindowSurface,
) -> Result<Vec<vk::Rect2D>, VulkanError> {
    device.swapchain_fn()?;
    device.ensure_can_present_to(surface)?;
    let instance = &device.instance;
    let swapchain = ash::khr::swapchain::Instance::new(&instance.entry, &instance.instance);
    let _exclusive = surface.exclusive();
    enumerate(
        "vkGetPhysicalDevicePresentRectanglesKHR",
        |count, rectangles| {
            // SAFETY: the physical device can present to the surface, and
            // `rectangles` is null or has room for `count` entries.
            unsafe {
                (swapchain.fp().get_physical_device_present_rectangles_khr)(
                    device.physical_device,
                    surface.raw(),
                    count,
                    rectangles,
                )
            }
        },
    )
}
