//! Window surfaces and the queries the swapchain needs from them.

use alloc::sync::Arc;

use ash::vk;
use bevy_log::info;
use bevy_window::RawHandleWrapper;
use raw_window_handle::RawWindowHandle;

use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;

/// A `VkSurfaceKHR` for one window.
pub struct WindowSurface {
    pub(crate) instance: Arc<InstanceShared>,
    pub(crate) surface: vk::SurfaceKHR,
    /// Keeps the underlying window alive until the surface is destroyed.
    _window: RawHandleWrapper,
}

/// What the surface supports on a given device, queried fresh before each swapchain build.
pub struct SurfaceSupport {
    /// Extents, image counts and transforms.
    pub capabilities: vk::SurfaceCapabilitiesKHR,
    /// Supported format and color space pairs.
    pub formats: Vec<vk::SurfaceFormatKHR>,
    /// Supported present modes.
    pub present_modes: Vec<vk::PresentModeKHR>,
}

impl WindowSurface {
    /// Creates a surface for the window behind `window`.
    pub fn new(
        instance: &Arc<InstanceShared>,
        window: &RawHandleWrapper,
    ) -> Result<Self, VulkanError> {
        let window_handle = window.get_window_handle();
        info!(
            "Creating Vulkan surface for a {} window",
            window_system_name(&window_handle)
        );
        // SAFETY: the handles come from a live window that `window` keeps alive, and
        // the instance was created with the surface extensions for this display.
        let surface = unsafe {
            ash_window::create_surface(
                &instance.entry,
                &instance.instance,
                window.get_display_handle(),
                window_handle,
                None,
            )
        }
        .during("vkCreate*SurfaceKHR")?;
        Ok(Self {
            instance: instance.clone(),
            surface,
            _window: window.clone(),
        })
    }

    /// Queries capabilities, formats and present modes for `physical_device`.
    pub fn support(
        &self,
        physical_device: vk::PhysicalDevice,
    ) -> Result<SurfaceSupport, VulkanError> {
        let surface_fn = &self.instance.surface_fn;
        // SAFETY: the surface and the physical device both belong to `self.instance`.
        unsafe {
            Ok(SurfaceSupport {
                capabilities: surface_fn
                    .get_physical_device_surface_capabilities(physical_device, self.surface)
                    .during("vkGetPhysicalDeviceSurfaceCapabilitiesKHR")?,
                formats: surface_fn
                    .get_physical_device_surface_formats(physical_device, self.surface)
                    .during("vkGetPhysicalDeviceSurfaceFormatsKHR")?,
                present_modes: surface_fn
                    .get_physical_device_surface_present_modes(physical_device, self.surface)
                    .during("vkGetPhysicalDeviceSurfacePresentModesKHR")?,
            })
        }
    }
}

impl Drop for WindowSurface {
    fn drop(&mut self) {
        // SAFETY: swapchains hold an `Arc` to their surface, so none remain.
        unsafe { self.instance.surface_fn.destroy_surface(self.surface, None) };
    }
}

fn window_system_name(handle: &RawWindowHandle) -> &'static str {
    match handle {
        RawWindowHandle::Wayland(_) => "Wayland",
        RawWindowHandle::Xlib(_) => "Xlib",
        RawWindowHandle::Xcb(_) => "Xcb",
        RawWindowHandle::Win32(_) => "Win32",
        RawWindowHandle::AppKit(_) => "AppKit",
        _ => "other",
    }
}
