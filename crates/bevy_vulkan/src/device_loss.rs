//! What happens when a device is lost: nothing on it can work again, so its
//! windows stop. Windows on another device, which an app gets by removing
//! [`VulkanDevice`] before it opens a window, go on.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

use bevy_ecs::prelude::*;
use bevy_log::{debug, error};
use bevy_vulkan_rhi::device::DeviceShared;

use crate::resources::VulkanDevice;
use crate::window::VulkanWindowState;

/// Run condition for opening windows: `false` once the device they would use
/// is lost. `true` before there is one, since the first window opens it.
pub(crate) fn device_usable(device: Option<Res<VulkanDevice>>) -> bool {
    device.is_none_or(|device| !device.0.is_lost())
}

/// Logs each lost device once.
pub(crate) fn report_device_loss(
    device: Option<Res<VulkanDevice>>,
    windows: Query<&VulkanWindowState>,
    mut reported: Local<Vec<Weak<DeviceShared>>>,
) {
    let current = device.iter().map(|device| &device.0);
    for device in current.chain(windows.iter().map(|window| &window.device)) {
        if is_new_loss(device, &mut reported) {
            error!(
                "A Vulkan device was lost, so its windows have stopped rendering; \
                 restart the app to resume"
            );
            // The device logs the driver's fault report only once a call of
            // its own has found the loss, and this one does.
            if let Err(error) = device.wait_idle() {
                debug!("The lost device confirms it: {error}");
            }
        }
    }
}

/// Whether `device` is lost and not in `reported` yet, which it then is.
fn is_new_loss(device: &Arc<DeviceShared>, reported: &mut Vec<Weak<DeviceShared>>) -> bool {
    reported.retain(|device| device.strong_count() > 0);
    let known = |other: &Weak<DeviceShared>| core::ptr::eq(other.as_ptr(), Arc::as_ptr(device));
    if !device.is_lost() || reported.iter().any(known) {
        return false;
    }
    reported.push(Arc::downgrade(device));
    true
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use bevy_ecs::system::RunSystemOnce;
    use bevy_vulkan_rhi::device::DeviceShared;
    use bevy_vulkan_rhi::device_request::DeviceRequest;
    use bevy_vulkan_rhi::error::VulkanError;
    use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};

    use super::*;

    #[test]
    fn rendering_may_run_before_a_device_is_opened() {
        assert!(World::new().run_system_once(device_usable).unwrap());
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn no_window_is_opened_on_a_lost_device() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        let mut world = World::new();
        world.insert_resource(VulkanDevice(device.clone()));

        for result in [vk::Result::ERROR_OUT_OF_HOST_MEMORY, vk::Result::TIMEOUT] {
            device.note_error(VulkanError::Call {
                call: "vkQueueSubmit2",
                result,
            });
        }
        assert!(world.run_system_once(device_usable).unwrap());

        device.note_error(VulkanError::Call {
            call: "vkQueueSubmit2",
            result: vk::Result::ERROR_DEVICE_LOST,
        });
        assert!(!world.run_system_once(device_usable).unwrap());
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn each_lost_device_is_reported_once() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let open =
            || DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        let devices = [open(), open()];
        let mut reported = Vec::new();
        let mut news = || {
            devices
                .each_ref()
                .map(|device| is_new_loss(device, &mut reported))
        };
        assert_eq!(news(), [false, false]);
        for (index, device) in devices.iter().enumerate() {
            device.note_error(VulkanError::Call {
                call: "vkQueueSubmit2",
                result: vk::Result::ERROR_DEVICE_LOST,
            });
            assert_eq!(news(), [index == 0, index == 1]);
            assert_eq!(news(), [false, false]);
        }
    }
}
