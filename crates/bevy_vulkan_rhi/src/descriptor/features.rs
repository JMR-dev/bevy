//! Reading the descriptor features and limits a device has enabled.

use alloc::vec::Vec;

use ash::vk;

use super::layout_limits::{
    acceleration_structure_limits, core_limits, inline_block_limits, resource_limit, Limit,
};
use super::DescriptorFeatures;
use crate::device::{extension_properties, DeviceShared};

/// The enabled descriptor features of `device`, with the limits they need.
pub fn descriptor_features(device: &DeviceShared) -> DescriptorFeatures {
    let features = device.enabled_features();
    let v12 = features
        .get::<vk::PhysicalDeviceVulkan12Features>()
        .unwrap_or_default();
    let v13 = features
        .get::<vk::PhysicalDeviceVulkan13Features>()
        .unwrap_or_default();
    let (max_inline_uniform_block_size, max_push_descriptors) = limits(device);
    let buffer_properties = descriptor_buffer_properties(device);
    DescriptorFeatures {
        partially_bound: v12.descriptor_binding_partially_bound == vk::TRUE,
        variable_count: v12.descriptor_binding_variable_descriptor_count == vk::TRUE,
        update_unused_while_pending: v12.descriptor_binding_update_unused_while_pending == vk::TRUE,
        update_after_bind: update_after_bind_types(&v12, &v13),
        inline_uniform_block: v13.inline_uniform_block == vk::TRUE,
        max_inline_uniform_block_size,
        max_push_descriptors,
        descriptor_buffer: buffer_properties.is_some(),
        max_embedded_samplers: buffer_properties
            .map_or(0, |properties| properties.max_embedded_immutable_samplers),
    }
}

/// Descriptor types whose update-after-bind feature is on.
fn update_after_bind_types(
    v12: &vk::PhysicalDeviceVulkan12Features<'_>,
    v13: &vk::PhysicalDeviceVulkan13Features<'_>,
) -> Vec<vk::DescriptorType> {
    let sampled = [
        vk::DescriptorType::SAMPLER,
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        vk::DescriptorType::SAMPLED_IMAGE,
    ];
    let groups: [(vk::Bool32, &[vk::DescriptorType]); 7] = [
        (
            v12.descriptor_binding_sampled_image_update_after_bind,
            &sampled,
        ),
        (
            v12.descriptor_binding_storage_image_update_after_bind,
            &[vk::DescriptorType::STORAGE_IMAGE],
        ),
        (
            v12.descriptor_binding_uniform_buffer_update_after_bind,
            &[vk::DescriptorType::UNIFORM_BUFFER],
        ),
        (
            v12.descriptor_binding_storage_buffer_update_after_bind,
            &[vk::DescriptorType::STORAGE_BUFFER],
        ),
        (
            v12.descriptor_binding_uniform_texel_buffer_update_after_bind,
            &[vk::DescriptorType::UNIFORM_TEXEL_BUFFER],
        ),
        (
            v12.descriptor_binding_storage_texel_buffer_update_after_bind,
            &[vk::DescriptorType::STORAGE_TEXEL_BUFFER],
        ),
        (
            v13.descriptor_binding_inline_uniform_block_update_after_bind,
            &[vk::DescriptorType::INLINE_UNIFORM_BLOCK],
        ),
    ];
    groups
        .into_iter()
        .filter(|(enabled, _)| *enabled == vk::TRUE)
        .flat_map(|(_, types)| types.iter().copied())
        .collect()
}

/// `maxInlineUniformBlockSize`, and `maxPushDescriptors` or 0 without
/// `VK_KHR_push_descriptor`.
fn limits(device: &DeviceShared) -> (u32, u32) {
    let mut push = vk::PhysicalDevicePushDescriptorPropertiesKHR::default();
    let mut v13 = vk::PhysicalDeviceVulkan13Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut v13);
    let push_enabled = device
        .enabled_extensions()
        .contains(&ash::khr::push_descriptor::NAME);
    if push_enabled {
        properties = properties.push_next(&mut push);
    }
    // SAFETY: the physical device belongs to the device's instance, and the
    // push struct is only chained when its extension is enabled.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    let max_push = if push_enabled {
        push.max_push_descriptors
    } else {
        0
    };
    (v13.max_inline_uniform_block_size, max_push)
}

/// The limits `device` puts on the descriptors of a pipeline layout.
pub(super) fn layout_limits(device: &DeviceShared) -> Vec<Limit> {
    let mut v12 = vk::PhysicalDeviceVulkan12Properties::default();
    let mut v13 = vk::PhysicalDeviceVulkan13Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default()
        .push_next(&mut v12)
        .push_next(&mut v13);
    // SAFETY: the physical device belongs to the device's instance.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    let mut limits = core_limits(device.limits(), &v12);
    limits.extend(inline_block_limits(&v13));
    let acceleration = extension_properties::<vk::PhysicalDeviceAccelerationStructurePropertiesKHR>(
        device,
        ash::khr::acceleration_structure::NAME,
    );
    if let Some(properties) = acceleration {
        limits.extend(acceleration_structure_limits(&properties));
    }
    limits
}

/// The limit `device` puts on the resources one stage of a pipeline reads.
pub(super) fn stage_resource_limit(device: &DeviceShared) -> Limit {
    let mut v12 = vk::PhysicalDeviceVulkan12Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut v12);
    // SAFETY: the physical device belongs to the device's instance.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    resource_limit(device.limits(), &v12)
}

/// `VK_EXT_descriptor_buffer`'s properties, or `None` unless the extension
/// and its `descriptorBuffer` feature are on.
pub(crate) fn descriptor_buffer_properties(
    device: &DeviceShared,
) -> Option<vk::PhysicalDeviceDescriptorBufferPropertiesEXT<'static>> {
    device.descriptor_buffer()?;
    let mut buffer = vk::PhysicalDeviceDescriptorBufferPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut buffer);
    // SAFETY: the physical device belongs to the device's instance, and the
    // struct is only chained when its extension is enabled.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_properties2(device.physical_device, &mut properties);
    }
    // The chain is gone once `properties` drops, so the copy holds no link.
    buffer.p_next = core::ptr::null_mut();
    Some(buffer)
}
