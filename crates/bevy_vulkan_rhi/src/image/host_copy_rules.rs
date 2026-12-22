//! What copies between host memory and an image, and layout changes on the
//! host, must agree on with the image. No Vulkan calls.

use ash::vk;

use super::format::{aspects, plane_count};
use super::range_rules::{covered, planes};
use super::view_rules::ImageFacts;
use super::{HostImageRegion, ImageError};
use crate::sparse::mip_extent;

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
    let layers = place
        .base_array_layer
        .checked_add(place.layer_count)
        .is_some_and(|end| place.layer_count > 0 && end <= image.array_layers);
    let packed = |stride: u32, size: u32| stride == 0 || stride >= size;
    let rules = [
        (
            image.samples == vk::SampleCountFlags::TYPE_1,
            "host copies need a single-sampled image",
        ),
        (
            place.mip_level < image.mip_levels,
            "the image has no such mip level",
        ),
        (layers, "the region's layers aren't all in the image"),
        (
            one_aspect(image.format, place.aspect_mask),
            "a host copy moves one aspect of the image's format",
        ),
        (
            texels_fit(image, region),
            "the region is empty or runs outside its mip level",
        ),
        (
            packed(region.row_length, region.extent.width)
                && packed(region.image_height, region.extent.height),
            "the region's rows would overlap in host memory",
        ),
    ];
    first_broken(&rules)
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

fn first_broken(rules: &[(bool, &'static str)]) -> Result<(), ImageError> {
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(ImageError::Invalid(reason)),
        None => Ok(()),
    }
}

/// Whether `aspect` is one that a region can name in an image of `format`:
/// a plane of a multi-planar one, or else one of the format's aspects.
fn one_aspect(format: vk::Format, aspect: vk::ImageAspectFlags) -> bool {
    if plane_count(format) > 1 {
        planes(format).contains(&aspect)
    } else {
        aspect.as_raw().count_ones() == 1 && aspects(format).contains(aspect)
    }
}

/// Whether the region's texels are all in its level, or its level's plane.
fn texels_fit(image: &ImageFacts<'_>, region: &HostImageRegion) -> bool {
    let place = region.subresource;
    let level = mip_extent(image.extent, place.mip_level);
    let size = plane_extent(image.format, place.aspect_mask, level);
    let fits = |offset: i32, count: u32, size: u32| {
        u32::try_from(offset)
            .ok()
            .and_then(|offset| offset.checked_add(count))
            .is_some_and(|end| count > 0 && end <= size)
    };
    let (offset, extent) = (region.offset, region.extent);
    fits(offset.x, extent.width, size.width)
        && fits(offset.y, extent.height, size.height)
        && fits(offset.z, extent.depth, size.depth)
}

/// The size of `aspect`'s plane in a level of `extent`: the chroma planes of
/// 4:2:0 and 4:2:2 formats are smaller than the image.
fn plane_extent(
    format: vk::Format,
    aspect: vk::ImageAspectFlags,
    extent: vk::Extent3D,
) -> vk::Extent3D {
    let chroma = vk::ImageAspectFlags::PLANE_1 | vk::ImageAspectFlags::PLANE_2;
    if !aspect.intersects(chroma) {
        return extent;
    }
    let (across, down) = chroma_divisor(format);
    vk::Extent3D {
        width: extent.width / across,
        height: extent.height / down,
        depth: extent.depth,
    }
}

/// How many texels of a multi-planar `format` each chroma texel spans.
fn chroma_divisor(format: vk::Format) -> (u32, u32) {
    use vk::Format as F;
    match format {
        F::G8_B8_R8_3PLANE_420_UNORM
        | F::G8_B8R8_2PLANE_420_UNORM
        | F::G10X6_B10X6_R10X6_3PLANE_420_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_420_UNORM_3PACK16
        | F::G16_B16_R16_3PLANE_420_UNORM
        | F::G16_B16R16_2PLANE_420_UNORM => (2, 2),
        F::G8_B8_R8_3PLANE_422_UNORM
        | F::G8_B8R8_2PLANE_422_UNORM
        | F::G10X6_B10X6_R10X6_3PLANE_422_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_422_UNORM_3PACK16
        | F::G16_B16_R16_3PLANE_422_UNORM
        | F::G16_B16R16_2PLANE_422_UNORM => (2, 1),
        _ => (1, 1),
    }
}
