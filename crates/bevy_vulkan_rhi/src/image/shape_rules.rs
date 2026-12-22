//! What an image's own description must agree on, whatever the device's
//! limits. No Vulkan calls.

use ash::vk;

use super::{ImageDesc, ImageError};

/// Checks `desc`'s size, levels, layers, samples and flags fit each other.
pub(super) fn check_shape(desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    let vk::Extent3D {
        width,
        height,
        depth,
    } = desc.extent;
    let single_sampled = desc.samples == vk::SampleCountFlags::TYPE_1;
    let cube = desc.flags.contains(vk::ImageCreateFlags::CUBE_COMPATIBLE);
    let cube_fits =
        desc.image_type == vk::ImageType::TYPE_2D && width == height && desc.array_layers >= 6;
    let rules = [
        (
            !desc.flags.contains(vk::ImageCreateFlags::DISJOINT),
            "disjoint images aren't supported",
        ),
        (
            width > 0 && height > 0 && depth > 0,
            "an image is at least one texel each way",
        ),
        (
            desc.mip_levels > 0 && desc.array_layers > 0,
            "an image has at least one mip level and layer",
        ),
        (
            desc.mip_levels <= full_mip_count(desc.extent),
            "the image is too small for its mip levels",
        ),
        (
            desc.samples.as_raw().count_ones() == 1,
            "an image has one sample count",
        ),
        (
            single_sampled || desc.mip_levels == 1,
            "a multisampled image has one mip level",
        ),
        (
            !cube || cube_fits,
            "a cube image is 2D and square, with at least six layers",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(ImageError::Invalid(reason)),
        None => Ok(()),
    }
}

/// The mip levels from `extent` down to one texel.
fn full_mip_count(extent: vk::Extent3D) -> u32 {
    let longest = extent.width.max(extent.height).max(extent.depth);
    u32::BITS - longest.leading_zeros()
}
