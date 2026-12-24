//! Surfaces without a window, and what a surface supports under one
//! present mode (`VK_EXT_surface_maintenance1`).

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;
use crate::surface::WindowSurface;
use crate::swapchain::SwapchainError;

/// What a surface supports under one present mode.
#[derive(Clone, Debug)]
pub struct PresentModeSupport {
    /// Image counts, extents and usages under the mode.
    pub capabilities: vk::SurfaceCapabilitiesKHR,
    /// Modes a swapchain made with this one may switch to, this one
    /// included.
    pub compatible_modes: Vec<vk::PresentModeKHR>,
    /// Scaling behaviors offered under the mode.
    pub scaling: vk::PresentScalingFlagsEXT,
}

impl WindowSurface {
    /// A surface that shows nothing, for testing presentation without a
    /// window. Needs `VK_EXT_headless_surface`.
    pub fn headless(instance: &Arc<InstanceShared>) -> Result<Self, VulkanError> {
        let headless = instance
            .headless_surface
            .as_ref()
            .ok_or(SwapchainError::NeedsExtension("VK_EXT_headless_surface"))?;
        let info = vk::HeadlessSurfaceCreateInfoEXT::default();
        // SAFETY: the instance enables the extension, and the surface is
        // destroyed before the instance through the `Arc` it holds.
        let surface = unsafe { headless.create_headless_surface(&info, None) }
            .during("vkCreateHeadlessSurfaceEXT")?;
        Ok(Self::from_raw(instance, surface, Box::new(())))
    }

    /// What the surface supports on `device`, which must be able to present
    /// to it, under `mode`, which the surface must offer. Needs
    /// `VK_EXT_surface_maintenance1`.
    pub fn mode_support(
        &self,
        device: &DeviceShared,
        mode: vk::PresentModeKHR,
    ) -> Result<PresentModeSupport, VulkanError> {
        let offered = self.support(device)?.present_modes;
        let physical_device = device.physical_device;
        let missing = SwapchainError::NeedsExtension("VK_EXT_surface_maintenance1");
        if !self
            .instance
            .enabled_extensions()
            .contains(&ash::ext::surface_maintenance1::NAME)
        {
            return Err(missing.into());
        }
        if !offered.contains(&mode) {
            return Err(SwapchainError::Unsupported("present mode").into());
        }
        let count = self.compatible_count(physical_device, mode)?;
        let mut modes = alloc::vec![vk::PresentModeKHR::default(); count as usize];
        let mut compatibility =
            vk::SurfacePresentModeCompatibilityEXT::default().present_modes(&mut modes);
        let mut scaling = vk::SurfacePresentScalingCapabilitiesEXT::default();
        let mut capabilities = vk::SurfaceCapabilities2KHR::default()
            .push_next(&mut compatibility)
            .push_next(&mut scaling);
        self.capabilities2(physical_device, mode, &mut capabilities)?;
        let surface_capabilities = capabilities.surface_capabilities;
        let filled = compatibility.present_mode_count as usize;
        let scaling_flags = scaling.supported_present_scaling;
        modes.truncate(filled);
        Ok(PresentModeSupport {
            capabilities: surface_capabilities,
            compatible_modes: modes,
            scaling: scaling_flags,
        })
    }

    /// How many modes are compatible with `mode`.
    fn compatible_count(
        &self,
        physical_device: vk::PhysicalDevice,
        mode: vk::PresentModeKHR,
    ) -> Result<u32, VulkanError> {
        let mut compatibility = vk::SurfacePresentModeCompatibilityEXT::default();
        let mut capabilities = vk::SurfaceCapabilities2KHR::default().push_next(&mut compatibility);
        self.capabilities2(physical_device, mode, &mut capabilities)?;
        Ok(compatibility.present_mode_count)
    }

    fn capabilities2(
        &self,
        physical_device: vk::PhysicalDevice,
        mode: vk::PresentModeKHR,
        capabilities: &mut vk::SurfaceCapabilities2KHR<'_>,
    ) -> Result<(), VulkanError> {
        let query =
            self.instance
                .surface_capabilities2
                .as_ref()
                .ok_or(SwapchainError::NeedsExtension(
                    "VK_KHR_get_surface_capabilities2",
                ))?;
        let mut present_mode = vk::SurfacePresentModeEXT::default().present_mode(mode);
        let info = vk::PhysicalDeviceSurfaceInfo2KHR::default()
            .surface(self.surface)
            .push_next(&mut present_mode);
        let _shared = self.shared();
        // SAFETY: `mode_support` checked the physical device can present to
        // the surface, which offers `mode`; no call has the surface to
        // itself, and the chained outputs live through the call.
        unsafe {
            query.get_physical_device_surface_capabilities2(physical_device, &info, capabilities)
        }
        .during("vkGetPhysicalDeviceSurfaceCapabilities2KHR")
    }
}
