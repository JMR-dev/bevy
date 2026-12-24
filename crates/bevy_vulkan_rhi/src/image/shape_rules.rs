//! What an image's own description must agree on, whatever the device's
//! limits. No Vulkan calls.

use ash::vk;

use super::flag_rules::check_extension_flags;
use super::format::{chroma_divisor, is_compressed};
use super::format_class::{plane_formats, viewable_as};
use super::{ImageDesc, ImageError};

type F = vk::ImageCreateFlags;

/// The flags of images with sparse memory.
pub(crate) const SPARSE_FLAGS: F = F::from_raw(
    F::SPARSE_BINDING.as_raw() | F::SPARSE_RESIDENCY.as_raw() | F::SPARSE_ALIASED.as_raw(),
);

/// Checks `desc`'s size, levels, layers, samples, flags and format fit each
/// other.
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
    first_broken(&rules)?;
    check_flags(desc)?;
    check_extension_flags(desc)?;
    check_chroma(desc)
}

/// Checks `desc`'s flags fit its type, its format and each other.
fn check_flags(desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    let sparse = desc.flags.intersects(SPARSE_FLAGS);
    let has = |flag| desc.flags.contains(flag);
    let block_views_fit = is_compressed(desc.format) && has(F::MUTABLE_FORMAT);
    let rules = [
        (
            !has(F::TYPE_2D_ARRAY_COMPATIBLE)
                || (desc.image_type == vk::ImageType::TYPE_3D && !sparse),
            "a 2D array compatible image is 3D and not sparse",
        ),
        (
            !has(F::BLOCK_TEXEL_VIEW_COMPATIBLE) || block_views_fit,
            "a block texel view compatible image is mutable, of a compressed format",
        ),
        (
            !has(F::PROTECTED) || !sparse,
            "a protected image isn't sparse",
        ),
        (
            has(F::MUTABLE_FORMAT) || desc.view_formats.len() <= 1,
            "an image that isn't mutable lists at most one view format",
        ),
        (
            !desc.view_formats.contains(&vk::Format::UNDEFINED),
            "an image's view formats are defined ones",
        ),
        (
            view_formats_fit(desc),
            "an image's view formats are compatible with its own",
        ),
    ];
    first_broken(&rules)
}

/// Whether each format `desc` lists can view the image or one plane.
fn view_formats_fit(desc: &ImageDesc<'_>) -> bool {
    let as_texels = desc.flags.contains(F::BLOCK_TEXEL_VIEW_COMPATIBLE);
    let mut viewed = plane_formats(desc.format).to_vec();
    viewed.push(desc.format);
    desc.view_formats.iter().all(|&view| {
        viewed
            .iter()
            .any(|&format| viewable_as(format, view, as_texels))
    })
}

/// Checks `desc`'s size holds whole chroma texels.
fn check_chroma(desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    let (across, down) = chroma_divisor(desc.format);
    let even = desc.extent.width.is_multiple_of(across) && desc.extent.height.is_multiple_of(down);
    first_broken(&[(
        even,
        "4:2:0 images have an even width and height, and 4:2:2 ones an even width",
    )])
}

/// Checks the `flags` of an image whose memory is bound whole, on a device
/// that has protected memory if `protected_memory`.
pub(super) fn check_whole_flags(flags: F, protected_memory: bool) -> Result<(), ImageError> {
    first_broken(&[
        (
            !flags.intersects(SPARSE_FLAGS),
            "sparse images are made with Image::new_sparse",
        ),
        (
            protected_memory || !flags.contains(F::PROTECTED),
            "a protected image needs the protectedMemory feature",
        ),
    ])
}

/// Refuses an image that breaks one of `rules`, for the first one's reason.
pub(super) fn first_broken(rules: &[(bool, &'static str)]) -> Result<(), ImageError> {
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
