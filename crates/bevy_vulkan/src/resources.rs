//! ECS resources that share the Vulkan instance and device with the sub-app's systems.

use alloc::sync::Arc;

use bevy_ecs::resource::Resource;

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::instance::InstanceShared;

/// The instance, shared with the Vulkan sub-app's systems.
#[derive(Resource, Clone)]
pub struct VulkanInstance(pub Arc<InstanceShared>);

/// The device, shared with the Vulkan sub-app's systems.
#[derive(Resource, Clone)]
pub struct VulkanDevice(pub Arc<DeviceShared>);
