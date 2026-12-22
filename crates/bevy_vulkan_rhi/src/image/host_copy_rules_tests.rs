//! Tests for the rules host copies and layout changes on the host meet.

use ash::vk;
use ash::vk::ImageAspectFlags as A;

use super::host_copy_rules::{check_level, check_region, check_transition};
use super::view_rules::ImageFacts;
use super::{HostImageRegion, ImageError};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const D32S8: vk::Format = vk::Format::D32_SFLOAT_S8_UINT;
const NV12: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
const NV16: vk::Format = vk::Format::G8_B8R8_2PLANE_422_UNORM;

const ONE_ASPECT: &str = "a host copy moves one aspect of the image's format";
const NO_LEVEL: &str = "the image has no such mip level";
const LAYERS: &str = "the region's layers aren't all in the image";
const TEXELS: &str = "the region is empty or runs outside its mip level";
const ROWS: &str = "the region's rows would overlap in host memory";

/// A 16x8 image of 3 levels and 2 layers.
fn image(format: vk::Format) -> ImageFacts<'static> {
    ImageFacts {
        image_type: vk::ImageType::TYPE_2D,
        format,
        extent: extent(16, 8),
        mip_levels: 3,
        array_layers: 2,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: vk::ImageUsageFlags::HOST_TRANSFER_EXT,
        flags: vk::ImageCreateFlags::empty(),
        view_formats: &[],
    }
}

fn extent(width: u32, height: u32) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth: 1,
    }
}

/// A region of level 0 from (`x`, `y`), tightly packed.
fn region(aspect: A, (x, y): (i32, i32), extent: vk::Extent3D) -> HostImageRegion {
    HostImageRegion {
        subresource: vk::ImageSubresourceLayers {
            aspect_mask: aspect,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        },
        offset: vk::Offset3D { x, y, z: 0 },
        extent,
        row_length: 0,
        image_height: 0,
    }
}

/// The color of `size` texels from the start of `level`, in `layers`.
fn placed(level: u32, layers: (u32, u32), size: vk::Extent3D) -> HostImageRegion {
    let mut region = region(A::COLOR, (0, 0), size);
    region.subresource.mip_level = level;
    region.subresource.base_array_layer = layers.0;
    region.subresource.layer_count = layers.1;
    region
}

fn strided(row_length: u32, image_height: u32) -> HostImageRegion {
    HostImageRegion {
        row_length,
        image_height,
        ..region(A::COLOR, (0, 0), extent(16, 8))
    }
}

#[test]
fn whole_levels_are_one_aspect_of_a_level_the_image_has() {
    for (format, aspect) in [(RGBA8, A::COLOR), (D32S8, A::DEPTH), (D32S8, A::STENCIL)] {
        assert_eq!(check_level(format, 3, 2, aspect), Ok(()), "{format:?}");
    }
    let planes = "the planes of a multi-planar image are copied by their own regions";
    let refusals = [
        (RGBA8, 3, A::COLOR, NO_LEVEL),
        (RGBA8, 32, A::COLOR, NO_LEVEL),
        (RGBA8, 0, A::DEPTH, ONE_ASPECT),
        (D32S8, 0, A::DEPTH | A::STENCIL, ONE_ASPECT),
        (D32S8, 0, A::empty(), ONE_ASPECT),
        (NV12, 0, A::COLOR, planes),
        (NV12, 0, A::PLANE_1, planes),
    ];
    for (format, level, aspect, reason) in refusals {
        assert_eq!(
            check_level(format, 3, level, aspect),
            Err(ImageError::Invalid(reason)),
            "{format:?} level {level} {aspect:?}"
        );
    }
}

#[test]
fn regions_inside_the_image_pass() {
    let whole = extent(16, 8);
    let passing = [
        (RGBA8, region(A::COLOR, (0, 0), whole)),
        (RGBA8, region(A::COLOR, (15, 7), extent(1, 1))),
        (RGBA8, placed(2, (0, 2), extent(4, 2))),
        (RGBA8, strided(16, 8)),
        (RGBA8, strided(20, 0)),
        (D32S8, region(A::STENCIL, (0, 0), whole)),
        (NV12, region(A::PLANE_0, (0, 0), whole)),
        (NV12, region(A::PLANE_1, (0, 0), extent(8, 4))),
        (NV16, region(A::PLANE_1, (0, 0), extent(8, 8))),
    ];
    for (format, region) in passing {
        assert_eq!(
            check_region(&image(format), &region),
            Ok(()),
            "{format:?} {region:?}"
        );
    }
}

#[test]
fn regions_outside_the_image_are_refused() {
    let one = extent(1, 1);
    let whole = extent(16, 8);
    let deep = vk::Extent3D { depth: 2, ..one };
    let refusals = [
        (RGBA8, region(A::COLOR, (0, 0), extent(64, 64)), TEXELS),
        (RGBA8, region(A::COLOR, (1, 0), whole), TEXELS),
        (RGBA8, region(A::COLOR, (0, 1), whole), TEXELS),
        (RGBA8, region(A::COLOR, (-1, 0), one), TEXELS),
        (RGBA8, region(A::COLOR, (1, 0), extent(u32::MAX, 1)), TEXELS),
        (RGBA8, region(A::COLOR, (0, 0), extent(0, 1)), TEXELS),
        (RGBA8, region(A::COLOR, (0, 0), deep), TEXELS),
        (RGBA8, placed(2, (0, 1), extent(5, 2)), TEXELS),
        (RGBA8, placed(3, (0, 1), one), NO_LEVEL),
        (RGBA8, placed(0, (1, 2), one), LAYERS),
        (RGBA8, placed(0, (0, 0), one), LAYERS),
        (RGBA8, placed(0, (1, u32::MAX), one), LAYERS),
        (RGBA8, strided(15, 0), ROWS),
        (RGBA8, strided(0, 7), ROWS),
        (RGBA8, region(A::DEPTH, (0, 0), one), ONE_ASPECT),
        (
            D32S8,
            region(A::DEPTH | A::STENCIL, (0, 0), one),
            ONE_ASPECT,
        ),
        (NV12, region(A::COLOR, (0, 0), one), ONE_ASPECT),
        (NV12, region(A::PLANE_1, (0, 0), extent(9, 4)), TEXELS),
        (NV12, region(A::PLANE_1, (0, 0), extent(8, 5)), TEXELS),
        (NV16, region(A::PLANE_1, (0, 0), extent(9, 8)), TEXELS),
    ];
    for (format, region, reason) in refusals {
        assert_eq!(
            check_region(&image(format), &region),
            Err(ImageError::Invalid(reason)),
            "{format:?} {region:?}"
        );
    }
    let multisampled = ImageFacts {
        samples: vk::SampleCountFlags::TYPE_4,
        ..image(RGBA8)
    };
    assert_eq!(
        check_region(&multisampled, &region(A::COLOR, (0, 0), one)),
        Err(ImageError::Invalid(
            "host copies need a single-sampled image"
        ))
    );
}

#[test]
fn transitions_stay_in_the_image() {
    let outside = "the range's levels and layers aren't all in the image";
    let aspect = "the image's format lacks the range's aspects";
    let rest = vk::REMAINING_MIP_LEVELS;
    let cases = [
        (RGBA8, A::COLOR, (0, 3), (0, 2), None),
        (RGBA8, A::COLOR, (1, rest), (1, rest), None),
        (D32S8, A::DEPTH | A::STENCIL, (0, 1), (0, 1), None),
        (RGBA8, A::COLOR, (0, 4), (0, 2), Some(outside)),
        (RGBA8, A::COLOR, (3, rest), (0, 2), Some(outside)),
        (RGBA8, A::COLOR, (0, 3), (1, 2), Some(outside)),
        (RGBA8, A::DEPTH, (0, 3), (0, 2), Some(aspect)),
        (RGBA8, A::empty(), (0, 3), (0, 2), Some(aspect)),
        (NV12, A::PLANE_0, (0, 1), (0, 1), Some(aspect)),
    ];
    for (format, aspect_mask, levels, layers, refusal) in cases {
        let range = vk::ImageSubresourceRange {
            aspect_mask,
            base_mip_level: levels.0,
            level_count: levels.1,
            base_array_layer: layers.0,
            layer_count: layers.1,
        };
        let expected = refusal.map_or(Ok(()), |reason| Err(ImageError::Invalid(reason)));
        assert_eq!(
            check_transition(&image(format), range),
            expected,
            "{format:?} {range:?}"
        );
    }
}
