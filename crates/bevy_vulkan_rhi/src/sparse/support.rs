//! What the device offers sparse resources: its enabled features, the
//! formats an image can be sparse in, and an image's block shapes.

use alloc::vec::Vec;

use ash::vk;

use super::SparseFeatures;
use crate::device::{extension_properties, DeviceShared};

/// The sparse features the device was made with.
pub(crate) fn enabled_sparse_features(device: &DeviceShared) -> SparseFeatures {
    let core = device.enabled_features().core();
    let on = |value: vk::Bool32| value == vk::TRUE;
    let samples = [
        (core.sparse_residency2_samples, vk::SampleCountFlags::TYPE_2),
        (core.sparse_residency4_samples, vk::SampleCountFlags::TYPE_4),
        (core.sparse_residency8_samples, vk::SampleCountFlags::TYPE_8),
        (
            core.sparse_residency16_samples,
            vk::SampleCountFlags::TYPE_16,
        ),
    ];
    SparseFeatures {
        binding: on(core.sparse_binding),
        residency_buffer: on(core.sparse_residency_buffer),
        residency_image_2d: on(core.sparse_residency_image2_d),
        residency_image_3d: on(core.sparse_residency_image3_d),
        residency_aliased: on(core.sparse_residency_aliased),
        residency_samples: samples
            .iter()
            .filter(|(enabled, _)| on(*enabled))
            .fold(vk::SampleCountFlags::empty(), |all, &(_, count)| {
                all | count
            }),
    }
}

/// The size of the address space sparse buffers of `usage` live in, which
/// `extendedSparseAddressSpace` makes larger for some usages.
pub(crate) fn buffer_address_space(device: &DeviceShared, usage: vk::BufferUsageFlags) -> u64 {
    let on = device
        .enabled_features()
        .is_on("extendedSparseAddressSpace");
    extension_properties::<vk::PhysicalDeviceExtendedSparseAddressSpacePropertiesNV>(
        device,
        ash::nv::extended_sparse_address_space::NAME,
    )
    .filter(|extended| on && extended.extended_sparse_buffer_usage_flags.contains(usage))
    .map_or(device.limits().sparse_address_space_size, |extended| {
        extended.extended_sparse_address_space_size
    })
}

/// What a sparse resident image of this shape would be: each aspect's
/// block shape and flags. Empty when the device can't make it sparse.
pub fn sparse_image_format_properties(
    device: &DeviceShared,
    info: &vk::PhysicalDeviceSparseImageFormatInfo2<'_>,
) -> Vec<vk::SparseImageFormatProperties> {
    let instance = &device.instance.instance;
    // SAFETY: the physical device belongs to this instance; the first call
    // only counts.
    let count = unsafe {
        instance
            .get_physical_device_sparse_image_format_properties2_len(device.physical_device(), info)
    };
    let mut properties = alloc::vec![vk::SparseImageFormatProperties2::default(); count];
    // SAFETY: as above, with room for every entry.
    unsafe {
        instance.get_physical_device_sparse_image_format_properties2(
            device.physical_device(),
            info,
            &mut properties,
        );
    }
    properties.iter().map(|entry| entry.properties).collect()
}

/// The block shapes and mip tails of a sparse resident `image`.
pub(crate) fn image_requirements(
    device: &DeviceShared,
    image: vk::Image,
) -> Vec<vk::SparseImageMemoryRequirements> {
    let info = vk::ImageSparseMemoryRequirementsInfo2::default().image(image);
    // SAFETY: the image belongs to this device; the first call only counts.
    let count = unsafe {
        device
            .raw()
            .get_image_sparse_memory_requirements2_len(&info)
    };
    let mut requirements = alloc::vec![vk::SparseImageMemoryRequirements2::default(); count];
    // SAFETY: as above, with room for every entry.
    unsafe {
        device
            .raw()
            .get_image_sparse_memory_requirements2(&info, &mut requirements);
    }
    requirements
        .iter()
        .map(|entry| entry.memory_requirements)
        .collect()
}
