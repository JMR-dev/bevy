//! Stops rendering when the device is lost, since nothing on it can work again.

use bevy_ecs::prelude::*;
use bevy_log::error;

use crate::resources::VulkanDevice;

/// Run condition: `false` once the device is lost. Also `true` before the
/// device is opened, so the systems that open it can run.
pub(crate) fn device_usable(device: Option<Res<VulkanDevice>>) -> bool {
    device.is_none_or(|device| !device.0.is_lost())
}

/// Logs once that rendering stopped because the device was lost.
pub(crate) fn report_device_loss(device: Option<Res<VulkanDevice>>, mut reported: Local<bool>) {
    if *reported || device_usable(device) {
        return;
    }
    error!("The Vulkan device was lost, so rendering has stopped; restart the app to resume");
    *reported = true;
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
    fn rendering_stops_once_the_device_is_lost() {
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
}
