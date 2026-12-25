//! The image flags extensions add: what must be on for each, and the images
//! they fit. No Vulkan calls.

use ash::vk;

use super::format::aspects;
use super::shape_rules::{first_broken, SPARSE_FLAGS};
use super::{ImageDesc, ImageError};
use crate::capabilities::capability::{Capability, Feature};

type F = vk::ImageCreateFlags;

/// Each flag an extension adds, with the feature that allows it, or the
/// extension when no feature does.
const EXTENSION_FLAGS: [(F, Capability); 8] = [
    (
        F::CORNER_SAMPLED_NV,
        Capability::Feature(Feature::CORNER_SAMPLED_IMAGE),
    ),
    (
        F::SAMPLE_LOCATIONS_COMPATIBLE_DEPTH_EXT,
        Capability::Extension(ash::ext::sample_locations::NAME),
    ),
    (
        F::SUBSAMPLED_EXT,
        Capability::Extension(ash::ext::fragment_density_map::NAME),
    ),
    (
        F::FRAGMENT_DENSITY_MAP_OFFSET_QCOM,
        Capability::Feature(Feature::FRAGMENT_DENSITY_MAP_OFFSET),
    ),
    (
        F::DESCRIPTOR_BUFFER_CAPTURE_REPLAY_EXT,
        Capability::Feature(Feature::DESCRIPTOR_BUFFER_CAPTURE_REPLAY),
    ),
    (
        F::TYPE_2D_VIEW_COMPATIBLE_EXT,
        Capability::Extension(ash::ext::image_2d_view_of_3d::NAME),
    ),
    (
        F::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT,
        Capability::Feature(Feature::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED),
    ),
    (
        F::VIDEO_PROFILE_INDEPENDENT_KHR,
        Capability::Feature(Feature::VIDEO_MAINTENANCE1),
    ),
];

/// Checks each of `flags` is one any device here takes, or one whose feature or
/// extension is on, as `has` says. Splitting an image between instances needs a
/// device made of several physical ones, which this crate doesn't open.
pub(super) fn check_enabled(flags: F, has: impl Fn(Capability) -> bool) -> Result<(), ImageError> {
    let core = SPARSE_FLAGS
        | F::MUTABLE_FORMAT
        | F::CUBE_COMPATIBLE
        | F::ALIAS
        | F::TYPE_2D_ARRAY_COMPATIBLE
        | F::BLOCK_TEXEL_VIEW_COMPATIBLE
        | F::EXTENDED_USAGE
        | F::PROTECTED
        | F::DISJOINT;
    let allowed = EXTENSION_FLAGS
        .iter()
        .filter(|(_, needed)| has(*needed))
        .fold(core, |allowed, (flag, _)| allowed | *flag);
    first_broken(&[(
        allowed.contains(flags),
        "the device isn't opened for one of the image's flags",
    )])
}

/// Checks the flags extensions add fit `desc`'s type, size, format, samples
/// and other flags.
pub(super) fn check_extension_flags(desc: &ImageDesc<'_>) -> Result<(), ImageError> {
    use vk::ImageType as T;
    let lacks = |flag| !desc.flags.contains(flag);
    let has_depth = aspects(desc.format).contains(vk::ImageAspectFlags::DEPTH);
    let is_flat = desc.image_type == T::TYPE_2D && lacks(F::CUBE_COMPATIBLE);
    first_broken(&[
        (
            lacks(F::TYPE_2D_VIEW_COMPATIBLE_EXT)
                || (desc.image_type == T::TYPE_3D && !desc.flags.intersects(SPARSE_FLAGS)),
            "a 2D view compatible image is 3D and not sparse",
        ),
        (
            lacks(F::CORNER_SAMPLED_NV) || corners_fit(desc),
            "a corner sampled image is 2D or 3D and wider than a texel each way, \
             without cube views or depth",
        ),
        (
            lacks(F::SAMPLE_LOCATIONS_COMPATIBLE_DEPTH_EXT) || has_depth,
            "only depth images are compatible with sample locations",
        ),
        (
            lacks(F::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT)
                || desc.samples == vk::SampleCountFlags::TYPE_1,
            "an image for multisampled rendering to one sample has one sample",
        ),
        (
            lacks(F::SUBSAMPLED_EXT) || (is_flat && desc.mip_levels == 1),
            "a subsampled image is 2D with one mip level, without cube views",
        ),
        (
            lacks(F::VIDEO_PROFILE_INDEPENDENT_KHR) || fits_any_profile(desc.usage),
            "an image independent of video profiles holds reference pictures only \
             for decoding, which also outputs to it",
        ),
    ])
}

/// Whether an image with `usage` can do without a video profile.
fn fits_any_profile(usage: vk::ImageUsageFlags) -> bool {
    type U = vk::ImageUsageFlags;
    let only_references =
        usage.contains(U::VIDEO_DECODE_DPB_KHR) && !usage.contains(U::VIDEO_DECODE_DST_KHR);
    !only_references && !usage.contains(U::VIDEO_ENCODE_DPB_KHR)
}

/// Whether `desc` can be corner sampled.
fn corners_fit(desc: &ImageDesc<'_>) -> bool {
    let is_color = !aspects(desc.format)
        .intersects(vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL);
    let wide = desc.extent.width > 1 && desc.extent.height > 1;
    let fits_type = match desc.image_type {
        vk::ImageType::TYPE_2D => wide,
        vk::ImageType::TYPE_3D => wide && desc.extent.depth > 1,
        _ => false,
    };
    fits_type && is_color && !desc.flags.contains(F::CUBE_COMPATIBLE)
}
