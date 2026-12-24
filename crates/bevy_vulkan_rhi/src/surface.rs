//! Window surfaces and the queries the swapchain needs from them.

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::any::Any;
use std::sync::{RwLockReadGuard, RwLockWriteGuard};

use ash::vk;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use tracing::info;

use crate::call_lock::CallLock;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;
use crate::swapchain::SwapchainError;

/// Whatever keeps a window's native handles valid, such as a shared window object.
pub type WindowOwner = Box<dyn Any + Send + Sync>;

/// A `VkSurfaceKHR` for one window.
pub struct WindowSurface {
    pub(crate) instance: Arc<InstanceShared>,
    pub(crate) surface: vk::SurfaceKHR,
    /// Held during calls that take the surface.
    calls: CallLock,
    /// Keeps the underlying window alive until the surface is destroyed.
    _window: WindowOwner,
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
    /// Creates a surface for the window behind `window_handle`.
    ///
    /// # Safety
    /// `display_handle` and `window_handle` must refer to a live window that stays
    /// valid for as long as `owner` is alive, and the instance must have been created
    /// with the surface extensions for `display_handle`.
    pub unsafe fn new(
        instance: &Arc<InstanceShared>,
        display_handle: RawDisplayHandle,
        window_handle: RawWindowHandle,
        owner: WindowOwner,
    ) -> Result<Self, VulkanError> {
        info!(
            "Creating Vulkan surface for a {} window",
            window_system_name(&window_handle)
        );
        // SAFETY: the caller guarantees the handles are live while `owner` lives, and
        // `owner` is stored in the surface; the instance has the surface extensions.
        let surface = unsafe {
            ash_window::create_surface(
                &instance.entry,
                &instance.instance,
                display_handle,
                window_handle,
                None,
            )
        }
        .during("vkCreate*SurfaceKHR")?;
        Ok(Self::from_raw(instance, surface, owner))
    }

    /// Takes ownership of `surface`, made from `instance`.
    pub(crate) fn from_raw(
        instance: &Arc<InstanceShared>,
        surface: vk::SurfaceKHR,
        owner: WindowOwner,
    ) -> Self {
        Self {
            instance: instance.clone(),
            surface,
            calls: CallLock::default(),
            _window: owner,
        }
    }

    /// Refuses use with an instance other than the one it was made from.
    pub(crate) fn check_instance(
        &self,
        instance: &Arc<InstanceShared>,
    ) -> Result<(), SwapchainError> {
        if Arc::ptr_eq(&self.instance, instance) {
            Ok(())
        } else {
            Err(SwapchainError::Invalid(
                "the surface is from another instance",
            ))
        }
    }

    /// Keeps other calls that take the surface out until the guard drops.
    pub(crate) fn exclusive(&self) -> RwLockWriteGuard<'_, ()> {
        self.calls.exclusive()
    }

    /// Keeps calls that need the surface to themselves out until the guard
    /// drops.
    pub(crate) fn shared(&self) -> RwLockReadGuard<'_, ()> {
        self.calls.shared()
    }

    /// The surface handle.
    pub fn raw(&self) -> vk::SurfaceKHR {
        self.surface
    }

    /// Queries capabilities, formats and present modes for `device`, which
    /// must be able to present to the surface.
    pub fn support(&self, device: &DeviceShared) -> Result<SurfaceSupport, VulkanError> {
        device.ensure_can_present_to(self)?;
        let physical_device = device.physical_device;
        let surface_fn = &self.instance.surface_fn;
        let _shared = self.shared();
        // SAFETY: the physical device can present to the surface, and no
        // call has it to itself.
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
