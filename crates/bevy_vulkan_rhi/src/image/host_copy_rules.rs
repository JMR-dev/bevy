//! What copies between host memory and an image, and layout changes on the
//! host, must agree on with the image. No Vulkan calls.

use ash::vk;

use super::format::{aspects, plane_count};
use super::range_rules::{covered, planes};
use super::region_rules::{check_box, named_layers, rows_are_blocks, rows_hold};
use super::shape_rules::first_broken;
use super::view_rules::ImageFacts;
use super::{HostImageRegion, ImageError};

/// Checks a host copy can move all of `level`'s `aspect`, in an image of
/// `format` with `mip_levels` levels.
pub(super) fn check_level(
    format: vk::Format,
    mip_levels: u32,
    level: u32,
    aspect: vk::ImageAspectFlags,
) -> Result<(), ImageError> {
    if level >= mip_levels {
        return Err(ImageError::Invalid("the image has no such mip level"));
    }
    if plane_count(format) > 1 {
        return Err(ImageError::Invalid(
            "the planes of a multi-planar image are copied by their own regions",
        ));
    }
    if !one_aspect(format, aspect) {
        return Err(ImageError::Invalid(
            "a host copy moves one aspect of the image's format",
        ));
    }
    Ok(())
}

/// Checks `region` lies in `image`, and that its rows and images don't
/// overlap in host memory.
pub(super) fn check_region(
    image: &ImageFacts<'_>,
    region: &HostImageRegion,
) -> Result<(), ImageError> {
    let place = region.subresource;
    let (length, height) = (region.row_length, region.image_height);
    first_broken(&[(
        image.samples == vk::SampleCountFlags::TYPE_1,
        "host copies need a single-sampled image",
    )])?;
    named_layers(image, place, false)?;
    first_broken(&[(
        one_aspect(image.format, place.aspect_mask),
        "a host copy moves one aspect of the image's format",
    )])?;
    check_box(image, place, region.offset, region.extent)?;
    first_broken(&[
        (
            rows_hold(length, height, region.extent),
            "the region's rows would overlap in host memory",
        ),
        (
            rows_are_blocks(length, height, image.format),
            "the rows and images in host memory aren't whole blocks",
        ),
    ])
}

/// Checks `range` names levels, layers and aspects of `image`.
pub(super) fn check_transition(
    image: &ImageFacts<'_>,
    range: vk::ImageSubresourceRange,
) -> Result<(), ImageError> {
    let levels = covered(range.base_mip_level, range.level_count, image.mip_levels);
    let layers = covered(
        range.base_array_layer,
        range.layer_count,
        image.array_layers,
    );
    let aspect = range.aspect_mask;
    let rules = [
        (
            levels.is_some() && layers.is_some(),
            "the range's levels and layers aren't all in the image",
        ),
        (
            !aspect.is_empty() && aspects(image.format).contains(aspect),
            "the image's format lacks the range's aspects",
        ),
    ];
    first_broken(&rules)
}

/// Whether `aspect` is one that a region can name in an image of `format`:
/// a plane of a multi-planar one, or else one of the format's aspects.
pub(super) fn one_aspect(format: vk::Format, aspect: vk::ImageAspectFlags) -> bool {
    if plane_count(format) > 1 {
        planes(format).contains(&aspect)
    } else {
        aspect.as_raw().count_ones() == 1 && aspects(format).contains(aspect)
    }
}
