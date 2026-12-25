//! What the device offers for ray tracing pipelines.

use ash::vk;

use super::{RayTracingError, SbtLimits};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};

/// The device's ray tracing pipeline limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayTracingLimits {
    /// Shader binding table sizes and alignments.
    pub sbt: SbtLimits,
    /// The deepest a pipeline may recurse.
    pub max_recursion_depth: u32,
    /// The largest hit attributes, in bytes.
    pub max_hit_attribute_size: u32,
    /// Bytes of a group handle captured for replay.
    pub replay_handle_size: u32,
    /// The most rays one trace may launch.
    pub max_dispatch_invocations: u32,
}

/// The device's ray tracing pipeline limits, if the extension is enabled.
pub fn ray_tracing_limits(device: &DeviceShared) -> Result<RayTracingLimits, RayTracingError> {
    let properties = extension_properties::<vk::PhysicalDeviceRayTracingPipelinePropertiesKHR>(
        device,
        ash::khr::ray_tracing_pipeline::NAME,
    )
    .ok_or(RayTracingError::NotEnabled)?;
    Ok(RayTracingLimits {
        sbt: SbtLimits {
            handle_size: properties.shader_group_handle_size,
            handle_alignment: properties.shader_group_handle_alignment,
            base_alignment: properties.shader_group_base_alignment,
            max_stride: properties.max_shader_group_stride,
        },
        max_recursion_depth: properties.max_ray_recursion_depth,
        max_dispatch_invocations: properties.max_ray_dispatch_invocation_count,
        max_hit_attribute_size: properties.max_ray_hit_attribute_size,
        replay_handle_size: properties.shader_group_handle_capture_replay_size,
    })
}

/// The extension's functions, if its pipelines are enabled.
pub(crate) fn functions(
    device: &DeviceShared,
) -> Result<&ash::khr::ray_tracing_pipeline::Device, RayTracingError> {
    if !device.has(Feature::RAY_TRACING_PIPELINE) {
        return Err(RayTracingError::NotEnabled);
    }
    device
        .extension_fns
        .ray_tracing_pipeline
        .as_ref()
        .ok_or(RayTracingError::NotEnabled)
}
