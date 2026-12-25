//! What the device offers sparse resources: its enabled features, the
//! formats an image can be sparse in, and an image's block shapes.

use alloc::vec::Vec;

use ash::vk;

use super::space::SpaceLimits;
use super::SparseFeatures;
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};
use crate::error::VulkanError;
use crate::image::format::image_format_properties;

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

/// The address space sparse resources live in, and whether one with a usage that
/// `has_extended` finds in the driver's list may use all of it. Without
/// `extendedSparseAddressSpace`, all may.
pub(super) fn address_space(
    device: &DeviceShared,
    has_extended: impl Fn(&vk::PhysicalDeviceExtendedSparseAddressSpacePropertiesNV<'_>) -> bool,
) -> (bool, SpaceLimits) {
    let standard = device.limits().sparse_address_space_size;
    let on = device.has(Feature::EXTENDED_SPARSE_ADDRESS_SPACE);
    let extended =
        extension_properties::<vk::PhysicalDeviceExtendedSparseAddressSpacePropertiesNV>(
            device,
            ash::nv::extended_sparse_address_space::NAME,
        )
        .filter(|_| on);
    let all = extended.map_or(standard, |space| space.extended_sparse_address_space_size);
    let is_extended = extended.is_some_and(|space| has_extended(&space));
    (is_extended, SpaceLimits { all, standard })
}

/// The kind of image [`sparse_image_format_properties`] asks about.
#[derive(Clone, Copy, Debug)]
pub struct SparseImageShape {
    /// The image's format.
    pub format: vk::Format,
    /// How many dimensions it has.
    pub image_type: vk::ImageType,
    /// Its one sample count.
    pub samples: vk::SampleCountFlags,
    /// What it is used for, one thing at least.
    pub usage: vk::ImageUsageFlags,
    /// How its texels are laid out: optimally or linearly. Images tiled by
    /// a DRM format modifier are never sparse here.
    pub tiling: vk::ImageTiling,
}

/// What a sparse resident image of this shape would be: each aspect's
/// block shape and flags. Empty when the device can't make it sparse, or
/// can't make such an image at all.
pub fn sparse_image_format_properties(
    device: &DeviceShared,
    shape: &SparseImageShape,
) -> Result<Vec<vk::SparseImageFormatProperties>, VulkanError> {
    if !can_make(device, shape)? {
        return Ok(Vec::new());
    }
    let info = vk::PhysicalDeviceSparseImageFormatInfo2::default()
        .format(shape.format)
        .ty(shape.image_type)
        .samples(shape.samples)
        .usage(shape.usage)
        .tiling(shape.tiling);
    let instance = &device.instance.instance;
    // SAFETY: the physical device belongs to this instance and can make such
    // an image; the first call only counts.
    let count = unsafe {
        instance.get_physical_device_sparse_image_format_properties2_len(
            device.physical_device(),
            &info,
        )
    };
    let mut properties = alloc::vec![vk::SparseImageFormatProperties2::default(); count];
    // SAFETY: as above, with room for every entry.
    unsafe {
        instance.get_physical_device_sparse_image_format_properties2(
            device.physical_device(),
            &info,
            &mut properties,
        );
    }
    Ok(properties.iter().map(|entry| entry.properties).collect())
}

/// Whether the device can make an image of `shape`, sparse or not, which
/// Vulkan requires before it is asked about sparse blocks.
fn can_make(device: &DeviceShared, shape: &SparseImageShape) -> Result<bool, VulkanError> {
    let one_count = shape.samples.as_raw().count_ones() == 1;
    // A DRM format modifier would have to be named too, which a shape can't.
    let tilings = [vk::ImageTiling::OPTIMAL, vk::ImageTiling::LINEAR];
    if !one_count || shape.usage.is_empty() || !tilings.contains(&shape.tiling) {
        return Ok(false);
    }
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(shape.format)
        .ty(shape.image_type)
        .tiling(shape.tiling)
        .usage(shape.usage);
    let limits = image_format_properties(device, &info)?;
    Ok(limits.is_some_and(|limits| limits.sample_counts.contains(shape.samples)))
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
