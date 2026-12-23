//! ECS resources that share the Vulkan instance and device with the sub-app's systems.

use alloc::sync::Arc;

use bevy_ecs::resource::Resource;

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::instance::InstanceShared;

/// The instance, shared with the Vulkan sub-app's systems. Only the
/// plugin makes one, for the app's display.
#[derive(Resource, Clone)]
pub struct VulkanInstance(pub(crate) Arc<InstanceShared>);

impl VulkanInstance {
    /// The instance.
    pub fn shared(&self) -> &Arc<InstanceShared> {
        &self.0
    }
}

/// The device, shared with the Vulkan sub-app's systems.
///
/// Only the plugin makes one, since its systems use it with the objects
/// they made on it:
///
/// ```compile_fail,E0423
/// use bevy_vulkan::{resources::VulkanDevice, rhi::device::DeviceShared};
///
/// fn replace(device: std::sync::Arc<DeviceShared>) -> VulkanDevice {
///     VulkanDevice(device)
/// }
/// ```
#[derive(Resource, Clone)]
pub struct VulkanDevice(pub(crate) Arc<DeviceShared>);

impl VulkanDevice {
    /// The device.
    pub fn shared(&self) -> &Arc<DeviceShared> {
        &self.0
    }
}
