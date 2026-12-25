//! Tests for the rules clears, copies, blits and resolves meet.

use ash::vk;
use ash::vk::Format as F;
use ash::vk::ImageAspectFlags as A;

use super::transfer_rules::{
    check_blit, check_color_clear, check_copy, check_depth_clear, check_resolve, filter_feature,
};
use super::view_rules::ImageFacts;
use super::ImageError;

const RGBA8: F = F::R8G8B8A8_UNORM;
const NV12: F = F::G8_B8R8_2PLANE_420_UNORM;
const PACKED_444: F = F::R10X6G10X6B10X6A10X6_UNORM_4PACK16;

const OUTSIDE: &str = "the range's levels and layers aren't all in the image";
const NOT_COLOR: &str = "color clears take uncompressed color images";
const ASPECTS: &str = "the image's format lacks the range's aspects";
const ONE_SIZE: &str = "copies need texels or blocks of one size";
const DEPTH_FORMAT: &str = "depth and stencil copy between images of one format";
const COPY_ASPECTS: &str = "a copied region names aspects of its images, one plane at a time";
const SAME_ASPECTS: &str = "a copy's aspects match, or are color opposite a plane";

fn refusal(result: Result<(), ImageError>) -> Option<&'static str> {
    match result {
        Ok(()) => None,
        Err(ImageError::Invalid(reason)) => Some(reason),
        Err(other) => panic!("not refused by a rule: {other:?}"),
    }
}

/// An image of 3 levels and 2 layers.
fn image(format: F) -> ImageFacts<'static> {
    ImageFacts {
        image_type: vk::ImageType::TYPE_2D,
        format,
        extent: vk::Extent3D {
            width: 16,
            height: 16,
            depth: 1,
        },
        mip_levels: 3,
        array_layers: 2,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: vk::ImageUsageFlags::TRANSFER_DST,
        flags: vk::ImageCreateFlags::empty(),
        view_formats: &[],
    }
}

fn range(aspect: A, (level, levels): (u32, u32), (layer, layers): (u32, u32)) -> Range {
    Range {
        aspect_mask: aspect,
        base_mip_level: level,
        level_count: levels,
        base_array_layer: layer,
        layer_count: layers,
    }
}

type Range = vk::ImageSubresourceRange;

#[test]
fn color_clears_stay_in_color_images() {
    let rest = vk::REMAINING_MIP_LEVELS;
    let whole = range(A::COLOR, (0, 3), (0, 2));
    let cases = [
        (RGBA8, whole, None),
        (RGBA8, range(A::COLOR, (1, rest), (1, rest)), None),
        (RGBA8, range(A::COLOR, (3, 1), (0, 1)), Some(OUTSIDE)),
        (RGBA8, range(A::COLOR, (2, 2), (0, 1)), Some(OUTSIDE)),
        (RGBA8, range(A::COLOR, (0, 1), (2, 1)), Some(OUTSIDE)),
        (RGBA8, range(A::COLOR, (0, 1), (1, 2)), Some(OUTSIDE)),
        (
            RGBA8,
            range(A::COLOR, (1, u32::MAX - 1), (0, 1)),
            Some(OUTSIDE),
        ),
        (RGBA8, range(A::DEPTH, (0, 1), (0, 1)), Some(ASPECTS)),
        (F::D32_SFLOAT, whole, Some(NOT_COLOR)),
        (F::BC7_UNORM_BLOCK, whole, Some(NOT_COLOR)),
        (NV12, whole, Some(NOT_COLOR)),
        (PACKED_444, whole, Some(NOT_COLOR)),
        (F::R64G64_SFLOAT, whole, None),
        (
            F::R64G64B64A64_SFLOAT,
            whole,
            Some("color clears take no more than two 64-bit components"),
        ),
    ];
    for (format, range, expected) in cases {
        let checked = check_color_clear(&image(format), &[whole, range]);
        assert_eq!(refusal(checked), expected, "{format:?}, {range:?}");
    }
}

#[test]
fn depth_clears_stay_in_depth_and_stencil_images() {
    let both = F::D32_SFLOAT_S8_UINT;
    let not_deep = "depth and stencil clears take images with either";
    let cases = [
        (both, range(A::DEPTH | A::STENCIL, (0, 3), (0, 2)), None),
        (both, range(A::STENCIL, (0, 1), (0, 1)), None),
        (
            F::D16_UNORM,
            range(A::STENCIL, (0, 1), (0, 1)),
            Some(ASPECTS),
        ),
        (both, range(A::empty(), (0, 1), (0, 1)), Some(ASPECTS)),
        (both, range(A::DEPTH, (3, 1), (0, 1)), Some(OUTSIDE)),
        (RGBA8, range(A::COLOR, (0, 1), (0, 1)), Some(not_deep)),
    ];
    for (format, range, expected) in cases {
        let checked = check_depth_clear(&image(format), &[range]);
        assert_eq!(refusal(checked), expected, "{format:?}, {range:?}");
    }
}

fn layers(aspect: A) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default().aspect_mask(aspect)
}

fn copy_refusal(src: (F, A), dst: (F, A)) -> Option<&'static str> {
    let region = vk::ImageCopy2::default()
        .src_subresource(layers(src.1))
        .dst_subresource(layers(dst.1));
    refusal(check_copy(src.0, dst.0, &[region]))
}

#[test]
fn copies_need_formats_of_one_size() {
    let (bc1, bc7) = (F::BC1_RGB_UNORM_BLOCK, F::BC7_UNORM_BLOCK);
    let (astc4, astc6) = (F::ASTC_4X4_UNORM_BLOCK, F::ASTC_6X6_UNORM_BLOCK);
    let blocks = "copies between compressed formats need blocks of one shape";
    let cases = [
        (RGBA8, RGBA8, None),
        (RGBA8, F::R32_SFLOAT, None),
        (RGBA8, F::R32G32B32A32_SFLOAT, Some(ONE_SIZE)),
        (bc7, F::R32G32B32A32_UINT, None),
        (bc7, bc1, Some(ONE_SIZE)),
        (bc7, astc4, None),
        (astc4, astc6, Some(blocks)),
        (F::UNDEFINED, RGBA8, Some(ONE_SIZE)),
    ];
    for (src, dst, expected) in cases {
        let refused = copy_refusal((src, A::COLOR), (dst, A::COLOR));
        assert_eq!(refused, expected, "{src:?} to {dst:?}");
    }
}

#[test]
fn copies_of_depth_and_stencil_need_one_format() {
    let (d32, both) = (F::D32_SFLOAT, F::D32_SFLOAT_S8_UINT);
    let cases = [
        ((d32, A::DEPTH), (d32, A::DEPTH), None),
        (
            (both, A::DEPTH | A::STENCIL),
            (both, A::DEPTH | A::STENCIL),
            None,
        ),
        (
            (d32, A::DEPTH),
            (F::X8_D24_UNORM_PACK32, A::DEPTH),
            Some(DEPTH_FORMAT),
        ),
        ((both, A::DEPTH), (both, A::STENCIL), Some(SAME_ASPECTS)),
        (
            (d32, A::DEPTH),
            (F::R32_SFLOAT, A::COLOR),
            Some(SAME_ASPECTS),
        ),
        ((d32, A::STENCIL), (d32, A::STENCIL), Some(COPY_ASPECTS)),
    ];
    for (src, dst, expected) in cases {
        assert_eq!(copy_refusal(src, dst), expected, "{src:?} to {dst:?}");
    }
}

#[test]
fn copies_of_planes_fit_the_planes_format() {
    let (r8, rg8) = (F::R8_UNORM, F::R8G8_UNORM);
    let cases = [
        ((NV12, A::PLANE_0), (r8, A::COLOR), None),
        ((rg8, A::COLOR), (NV12, A::PLANE_1), None),
        ((NV12, A::PLANE_1), (NV12, A::PLANE_1), None),
        ((NV12, A::PLANE_1), (r8, A::COLOR), Some(ONE_SIZE)),
        ((NV12, A::PLANE_0), (NV12, A::PLANE_1), Some(ONE_SIZE)),
        ((NV12, A::COLOR), (NV12, A::COLOR), Some(COPY_ASPECTS)),
        ((NV12, A::PLANE_2), (r8, A::COLOR), Some(COPY_ASPECTS)),
        ((r8, A::PLANE_0), (NV12, A::PLANE_0), Some(COPY_ASPECTS)),
        (
            (NV12, A::PLANE_0),
            (F::S8_UINT, A::STENCIL),
            Some(SAME_ASPECTS),
        ),
    ];
    for (src, dst, expected) in cases {
        assert_eq!(copy_refusal(src, dst), expected, "{src:?} to {dst:?}");
    }
}

#[test]
fn every_region_of_a_copy_is_checked() {
    let region = |aspect| {
        vk::ImageCopy2::default()
            .src_subresource(layers(aspect))
            .dst_subresource(layers(aspect))
    };
    let checked = check_copy(RGBA8, RGBA8, &[region(A::COLOR), region(A::DEPTH)]);
    assert_eq!(refusal(checked), Some(COPY_ASPECTS));
}

#[test]
fn blits_convert_only_between_like_numbers() {
    let integers = "blits don't convert to or from integers";
    let deep = "depth and stencil blit between images of one format";
    let planes = "blits don't take formats that need a YCbCr conversion";
    let nearest = vk::Filter::NEAREST;
    let (uint, sint, d32) = (F::R8G8B8A8_UINT, F::R8G8B8A8_SINT, F::D32_SFLOAT);
    let cases = [
        (RGBA8, F::R16G16B16A16_SFLOAT, vk::Filter::LINEAR, None),
        (uint, F::R32_UINT, nearest, None),
        (sint, F::R32_SINT, nearest, None),
        (uint, sint, nearest, Some(integers)),
        (RGBA8, uint, nearest, Some(integers)),
        (sint, RGBA8, nearest, Some(integers)),
        (d32, d32, nearest, None),
        (d32, F::D16_UNORM, nearest, Some(deep)),
        (F::S8_UINT, F::R8_UINT, nearest, Some(deep)),
        (
            d32,
            d32,
            vk::Filter::LINEAR,
            Some("depth and stencil blit with the nearest filter"),
        ),
        (NV12, RGBA8, nearest, Some(planes)),
        (RGBA8, F::G8B8G8R8_422_UNORM, nearest, Some(planes)),
        (PACKED_444, RGBA8, nearest, Some(planes)),
        (RGBA8, PACKED_444, nearest, Some(planes)),
    ];
    for (src, dst, filter, expected) in cases {
        let checked = check_blit(src, dst, filter);
        assert_eq!(refusal(checked), expected, "{src:?} to {dst:?}, {filter:?}");
    }
}

#[test]
fn resolves_keep_the_color_format() {
    let cases = [
        (RGBA8, RGBA8, None),
        (
            RGBA8,
            F::R8G8B8A8_SRGB,
            Some("resolves need images of one format"),
        ),
        (
            F::D32_SFLOAT,
            F::D32_SFLOAT,
            Some("resolves outside a render pass take color images"),
        ),
    ];
    for (src, dst, expected) in cases {
        assert_eq!(
            refusal(check_resolve(src, dst)),
            expected,
            "{src:?} to {dst:?}"
        );
    }
}

#[test]
fn filters_need_their_format_feature() {
    let linear = "SAMPLED_IMAGE_FILTER_LINEAR";
    let cubic = "SAMPLED_IMAGE_FILTER_CUBIC";
    let (flat, deep) = (vk::ImageType::TYPE_2D, vk::ImageType::TYPE_3D);
    let feature = |filter, image_type| match filter_feature(filter, image_type) {
        Ok(needed) => Ok(needed.map(|(_, name)| name)),
        Err(ImageError::Invalid(reason)) => Err(reason),
        Err(other) => panic!("not refused by a rule: {other:?}"),
    };
    assert_eq!(feature(vk::Filter::NEAREST, deep), Ok(None));
    assert_eq!(feature(vk::Filter::LINEAR, deep), Ok(Some(linear)));
    assert_eq!(feature(vk::Filter::CUBIC_EXT, flat), Ok(Some(cubic)));
    assert_eq!(
        feature(vk::Filter::CUBIC_EXT, deep),
        Err("cubic blits read 2D images")
    );
    assert_eq!(
        feature(vk::Filter::from_raw(7), flat),
        Err("blits filter nearest, linear or cubic")
    );
}
