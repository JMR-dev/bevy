//! Display power and events (`VK_EXT_display_control`): fences that signal
//! on hotplug or on a display's first pixel out.

use alloc::sync::Arc;

use ash::vk;

use super::fns::needs;
use super::query::Displays;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A fence that signals once when a display event happens. Destroyed on drop.
pub struct EventFence {
    device: Arc<DeviceShared>,
    fence: vk::Fence,
}

impl EventFence {
    /// Whether the event has happened.
    pub fn is_signaled(&self) -> Result<bool, VulkanError> {
        // SAFETY: the fence belongs to this device and lives until drop.
        let status = unsafe { self.device.raw().get_fence_status(self.fence) };
        self.device.noted(status, "vkGetFenceStatus")
    }

    /// The fence handle, to wait on with other fences.
    pub fn raw(&self) -> vk::Fence {
        self.fence
    }
}

impl Drop for EventFence {
    fn drop(&mut self) {
        // SAFETY: nothing waits on the fence once its owner drops it.
        unsafe { self.device.raw().destroy_fence(self.fence, None) };
    }
}

impl Displays {
    fn control(&self) -> Result<&ash::ext::display_control::Device, VulkanError> {
        let control = self.device.extension_fns.display_control.as_ref();
        Ok(needs(control, "VK_EXT_display_control")?)
    }

    /// A fence that signals when a display is connected or disconnected.
    pub fn register_hotplug_event(&self) -> Result<EventFence, VulkanError> {
        let control = self.control()?;
        let info =
            vk::DeviceEventInfoEXT::default().device_event(vk::DeviceEventTypeEXT::DISPLAY_HOTPLUG);
        let mut fence = vk::Fence::null();
        // SAFETY: `info` is valid; the new fence is owned by the result.
        unsafe {
            (control.fp().register_device_event_ext)(
                self.device.raw().handle(),
                &raw const info,
                core::ptr::null(),
                &raw mut fence,
            )
        }
        .result()
        .during("vkRegisterDeviceEventEXT")?;
        Ok(self.event_fence(fence))
    }

    /// A fence that signals when `display`, taken over, next sends its
    /// first pixel out.
    pub fn register_first_pixel_out(
        &self,
        display: vk::DisplayKHR,
    ) -> Result<EventFence, VulkanError> {
        let control = self.control()?;
        self.check_display(display)?;
        let info = vk::DisplayEventInfoEXT::default()
            .display_event(vk::DisplayEventTypeEXT::FIRST_PIXEL_OUT);
        let mut fence = vk::Fence::null();
        let shared = self.device.instance.shared_displays();
        // SAFETY: `display` belongs to this device's GPU, and no call has it
        // to itself; the new fence is owned by the result.
        unsafe {
            (control.fp().register_display_event_ext)(
                self.device.raw().handle(),
                display,
                &raw const info,
                core::ptr::null(),
                &raw mut fence,
            )
        }
        .result()
        .during("vkRegisterDisplayEventEXT")?;
        drop(shared);
        Ok(self.event_fence(fence))
    }

    /// Turns a display taken over on, off or to standby.
    pub fn set_power_state(
        &self,
        display: vk::DisplayKHR,
        state: vk::DisplayPowerStateEXT,
    ) -> Result<(), VulkanError> {
        let control = self.control()?;
        self.check_display(display)?;
        let info = vk::DisplayPowerInfoEXT::default().power_state(state);
        let _shared = self.device.instance.shared_displays();
        // SAFETY: `display` belongs to this device's GPU, and no call has it
        // to itself.
        unsafe {
            (control.fp().display_power_control_ext)(
                self.device.raw().handle(),
                display,
                &raw const info,
            )
        }
        .result()
        .during("vkDisplayPowerControlEXT")
    }

    fn event_fence(&self, fence: vk::Fence) -> EventFence {
        EventFence {
            device: self.device.clone(),
            fence,
        }
    }
}
