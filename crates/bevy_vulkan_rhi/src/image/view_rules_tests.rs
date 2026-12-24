//! Tests for the rules image views meet.

use ash::vk;
use ash::vk::{ImageAspectFlags as A, ImageCreateFlags as F, ImageType as I, ImageViewType as V};

use super::range_rules::{covered, has_aspect};
use super::view_rules::{
    check_conversion, check_rate_view, check_view, check_view_features, viewed_extent,
    ConvertedView, ImageFacts, ViewSupport,
};
use super::{ImageError, ImageViewDesc};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SRGB: vk::Format = vk::Format::R8G8B8A8_SRGB;
const NV12: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const SAMPLED: vk::ImageUsageFlags = vk::ImageUsageFlags::SAMPLED;
const REST: u32 = vk::REMAINING_MIP_LEVELS;

const TYPE: &str = "the view's type doesn't fit the image's type, flags and samples";
const ASPECT: &str = "the image's format lacks the view's aspects";
const RANGE: &str = "the view's levels and layers don't fit the image or the view's type";
const FORMAT: &str = "the image can't be viewed in this format";
const USAGE: &str = "the view's usage isn't one the image has and views can use";

/// A sampled 16x16 image of 3 levels and 12 layers.
fn array() -> ImageFacts<'static> {
    ImageFacts {
        image_type: I::TYPE_2D,
        format: RGBA8,
        extent: vk::Extent3D {
            width: 16,
            height: 16,
            depth: 1,
        },
        mip_levels: 3,
        array_layers: 12,
        samples: vk::SampleCountFlags::TYPE_1,
        usage: SAMPLED,
        flags: F::empty(),
        view_formats: &[],
    }
}

/// A 16x16x16 image of 3 levels.
fn volume(flags: F) -> ImageFacts<'static> {
    ImageFacts {
        image_type: I::TYPE_3D,
        extent: vk::Extent3D {
            width: 16,
            height: 16,
            depth: 16,
        },
        array_layers: 1,
        flags,
        ..array()
    }
}

fn formatted(format: vk::Format, flags: F) -> ImageFacts<'static> {
    ImageFacts {
        format,
        flags,
        ..array()
    }
}

/// A color view of `levels` and `layers`, each a base and a count.
fn view(view_type: V, levels: (u32, u32), layers: (u32, u32)) -> ImageViewDesc<'static> {
    ImageViewDesc {
        name: "view",
        view_type,
        format: RGBA8,
        components: vk::ComponentMapping::default(),
        range: vk::ImageSubresourceRange {
            aspect_mask: A::COLOR,
            base_mip_level: levels.0,
            level_count: levels.1,
            base_array_layer: layers.0,
            layer_count: layers.1,
        },
        usage: None,
        ycbcr: None,
    }
}

/// A device that has cube arrays, but views blocks as texels a layer at a time.
const ALL_BUT_BLOCK_LAYERS: ViewSupport = ViewSupport {
    cube_arrays: true,
    block_layers: false,
};

/// A view of one layer's `aspect` as `format`.
fn viewed_as(format: vk::Format, aspect: A) -> ImageViewDesc<'static> {
    let mut desc = view(V::TYPE_2D, (0, 1), (0, 1));
    desc.format = format;
    desc.range.aspect_mask = aspect;
    desc
}

fn check_all(cases: &[(ImageFacts<'_>, ImageViewDesc<'_>, Option<&'static str>)]) {
    for (image, desc, refusal) in cases {
        let expected = refusal.map_or(Ok(()), |reason| Err(ImageError::Invalid(reason)));
        assert_eq!(
            check_view(image, desc, ALL_BUT_BLOCK_LAYERS),
            expected,
            "{image:?} {desc:?}"
        );
    }
}

#[test]
fn shading_rate_views_are_flat_with_the_layers_allowed() {
    let rates = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    let image = ImageFacts {
        usage: rates | SAMPLED,
        ..array()
    };
    let one = view(V::TYPE_2D, (0, 1), (0, 1));
    let layers = view(V::TYPE_2D_ARRAY, (0, 1), (0, 2));
    let rest = view(V::TYPE_2D_ARRAY, (0, 1), (0, REST));
    let cube = view(V::CUBE, (0, 1), (0, 6));
    let mut sampled = layers;
    sampled.usage = Some(SAMPLED);
    let flat = Err(ImageError::Invalid(
        "views of shading rate images are 2D or 2D arrays",
    ));
    let single = Err(ImageError::Invalid(
        "the device's shading rate attachments have one layer",
    ));
    let cases = [
        (image, one, false, Ok(())),
        (image, layers, false, single),
        (image, rest, false, single),
        (image, layers, true, Ok(())),
        (image, sampled, false, Ok(())),
        (image, cube, true, flat),
        (array(), cube, false, Ok(())),
    ];
    for (image, desc, layered, expected) in cases {
        let checked = check_rate_view(&image, &desc, layered, false);
        assert_eq!(checked, expected, "{image:?} {desc:?} {layered}");
    }
}

#[test]
fn views_of_nvidias_shading_rate_images_have_their_format() {
    let rates = ImageFacts {
        usage: vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
        ..array()
    };
    let one = view(V::TYPE_2D, (0, 1), (0, 1));
    let mut indices = one;
    indices.format = vk::Format::R8_UINT;
    let refusal = Err(ImageError::Invalid(
        "views of NVIDIA's shading rate images are R8_UINT",
    ));
    for (image, desc, nvidia, expected) in [
        (rates, indices, true, Ok(())),
        (rates, one, true, refusal),
        (rates, one, false, Ok(())),
        (array(), one, true, Ok(())),
    ] {
        let checked = check_rate_view(&image, &desc, true, nvidia);
        assert_eq!(checked, expected, "{image:?} {desc:?} {nvidia}");
    }
}

#[test]
fn counts_cover_levels_and_layers_that_exist() {
    assert_eq!(covered(0, 3, 3), Some(3));
    assert_eq!(covered(2, 1, 3), Some(1));
    assert_eq!(covered(1, REST, 3), Some(2));
    for (base, count) in [(0, 0), (0, 4), (3, 1), (3, REST), (4, REST), (1, REST - 1)] {
        assert_eq!(covered(base, count, 3), None, "{count} from {base}");
    }
}

#[test]
fn aspects_are_the_formats_or_one_plane() {
    let both = A::DEPTH | A::STENCIL;
    let depth_stencil = vk::Format::D24_UNORM_S8_UINT;
    let present = [
        (RGBA8, A::COLOR),
        (depth_stencil, both),
        (depth_stencil, A::STENCIL),
        (NV12, A::COLOR),
        (NV12, A::PLANE_1),
    ];
    for (format, aspect) in present {
        assert!(has_aspect(format, aspect), "{format:?} {aspect:?}");
    }
    let absent = [
        (RGBA8, A::empty()),
        (RGBA8, A::DEPTH),
        (RGBA8, A::PLANE_0),
        (DEPTH, both),
        (NV12, A::PLANE_2),
        (NV12, A::PLANE_0 | A::PLANE_1),
        (NV12, A::COLOR | A::PLANE_0),
    ];
    for (format, aspect) in absent {
        assert!(!has_aspect(format, aspect), "{format:?} {aspect:?}");
    }
}

#[test]
fn view_types_fit_their_images() {
    let cube = formatted(RGBA8, F::CUBE_COMPATIBLE);
    let multisampled = ImageFacts {
        samples: vk::SampleCountFlags::TYPE_4,
        mip_levels: 1,
        ..cube
    };
    let slices = volume(F::TYPE_2D_ARRAY_COMPATIBLE);
    let one_slice = volume(F::TYPE_2D_VIEW_COMPATIBLE_EXT);
    let one = (0, 1);
    check_all(&[
        (array(), view(V::TYPE_2D, one, one), None),
        (array(), view(V::TYPE_1D, one, one), Some(TYPE)),
        (array(), view(V::TYPE_3D, one, one), Some(TYPE)),
        (array(), view(V::CUBE, one, (0, 6)), Some(TYPE)),
        (cube, view(V::CUBE, one, (0, 6)), None),
        (multisampled, view(V::TYPE_2D_ARRAY, one, (0, 12)), None),
        (multisampled, view(V::CUBE, one, (0, 6)), Some(TYPE)),
        (volume(F::empty()), view(V::TYPE_3D, (0, 3), one), None),
        (volume(F::empty()), view(V::TYPE_2D, one, one), Some(TYPE)),
        (one_slice, view(V::TYPE_2D, one, (15, 1)), None),
        (one_slice, view(V::TYPE_2D_ARRAY, one, one), Some(TYPE)),
        (slices, view(V::TYPE_2D_ARRAY, one, (0, 16)), None),
    ]);
}

#[test]
fn views_swizzle_with_values_vulkan_defines() {
    use vk::ComponentSwizzle as S;
    let plain = view(V::TYPE_2D, (0, 1), (0, 1));
    let blue_from = |b| ImageViewDesc {
        components: vk::ComponentMapping {
            r: S::ONE,
            b,
            ..plain.components
        },
        ..plain
    };
    let undefined = Some("a view's swizzle isn't one Vulkan defines");
    check_all(&[
        (array(), blue_from(S::A), None),
        (array(), blue_from(S::from_raw(7)), undefined),
        (array(), blue_from(S::from_raw(-1)), undefined),
    ]);
}

#[test]
fn only_cube_arrays_need_the_cube_array_feature() {
    let cube = formatted(RGBA8, F::CUBE_COMPATIBLE);
    let of_type = |view_type| view(view_type, (0, 1), (0, 6));
    let without = ViewSupport {
        cube_arrays: false,
        block_layers: false,
    };
    for view_type in [V::CUBE, V::TYPE_2D_ARRAY] {
        assert_eq!(check_view(&cube, &of_type(view_type), without), Ok(()));
    }
    assert_eq!(
        check_view(&cube, &of_type(V::CUBE_ARRAY), without),
        Err(ImageError::Invalid(
            "cube array views need the imageCubeArray feature"
        ))
    );
}

#[test]
fn view_ranges_stay_in_their_images() {
    let cube = formatted(RGBA8, F::CUBE_COMPATIBLE);
    let slices = volume(F::TYPE_2D_ARRAY_COMPATIBLE);
    let one = (0, 1);
    check_all(&[
        (array(), view(V::TYPE_2D_ARRAY, (0, REST), (0, REST)), None),
        (array(), view(V::TYPE_2D_ARRAY, (2, 1), (4, 8)), None),
        (array(), view(V::TYPE_2D, (3, 1), one), Some(RANGE)),
        (array(), view(V::TYPE_2D, (0, 4), one), Some(RANGE)),
        (array(), view(V::TYPE_2D, (0, 0), one), Some(RANGE)),
        (array(), view(V::TYPE_2D, one, (12, 1)), Some(RANGE)),
        (array(), view(V::TYPE_2D_ARRAY, one, (4, 9)), Some(RANGE)),
        (array(), view(V::TYPE_2D, one, (0, 2)), Some(RANGE)),
        (array(), view(V::TYPE_2D, one, (0, REST)), Some(RANGE)),
        (array(), view(V::TYPE_2D, one, (11, REST)), None),
        (cube, view(V::CUBE, one, (0, 5)), Some(RANGE)),
        (cube, view(V::CUBE_ARRAY, one, (0, 12)), None),
        (cube, view(V::CUBE_ARRAY, one, (0, 7)), Some(RANGE)),
        (slices, view(V::TYPE_2D_ARRAY, (2, 1), (0, 4)), None),
        (slices, view(V::TYPE_2D_ARRAY, (2, 1), (0, 5)), Some(RANGE)),
        (slices, view(V::TYPE_2D, (0, 2), one), Some(RANGE)),
        (array(), viewed_as(RGBA8, A::DEPTH), Some(ASPECT)),
    ]);
}

#[test]
fn view_formats_are_the_images_unless_it_is_mutable() {
    let fixed = array();
    let mutable = formatted(RGBA8, F::MUTABLE_FORMAT);
    let listed = ImageFacts {
        view_formats: &[RGBA8, SRGB],
        ..mutable
    };
    let mutable_depth = formatted(DEPTH, F::MUTABLE_FORMAT);
    let planar = formatted(NV12, F::MUTABLE_FORMAT);
    let r32 = vk::Format::R32_UINT;
    let r8 = vk::Format::R8_UNORM;
    check_all(&[
        (fixed, viewed_as(RGBA8, A::COLOR), None),
        (fixed, viewed_as(SRGB, A::COLOR), Some(FORMAT)),
        (mutable, viewed_as(SRGB, A::COLOR), None),
        (mutable, viewed_as(DEPTH, A::COLOR), Some(FORMAT)),
        (listed, viewed_as(SRGB, A::COLOR), None),
        (listed, viewed_as(r32, A::COLOR), Some(FORMAT)),
        (mutable_depth, viewed_as(DEPTH, A::DEPTH), None),
        (mutable_depth, viewed_as(r32, A::DEPTH), Some(FORMAT)),
        (planar, viewed_as(NV12, A::COLOR), None),
        (planar, viewed_as(r8, A::PLANE_0), None),
        (planar, viewed_as(r8, A::COLOR), Some(FORMAT)),
        (planar, viewed_as(NV12, A::PLANE_0), Some(FORMAT)),
        (
            formatted(NV12, F::empty()),
            viewed_as(r8, A::PLANE_0),
            Some(FORMAT),
        ),
    ]);
}

const RGBA10X6: vk::Format = vk::Format::R10X6G10X6B10X6A10X6_UNORM_4PACK16;

#[test]
fn views_in_ycbcr_formats_are_sampled_through_a_conversion() {
    let packed = vk::Format::G8B8G8R8_422_UNORM;
    let full = vk::Format::G8_B8R8_2PLANE_444_UNORM;
    let plain = |format| ConvertedView {
        format,
        usage: SAMPLED,
        identity_swizzle: true,
        conversion: None,
    };
    let converted = |format| ConvertedView {
        conversion: Some(format),
        ..plain(format)
    };
    let decoded = ConvertedView {
        usage: vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR,
        ..plain(NV12)
    };
    let swizzled = |view| ConvertedView {
        identity_swizzle: false,
        ..view
    };
    let elsewhere = ConvertedView {
        conversion: Some(full),
        ..plain(NV12)
    };
    let missing = Some("sampled views in a YCbCr format need a conversion");
    let mapped = Some("a view with a YCbCr conversion can't have a swizzle");
    let other = Some("a view's YCbCr conversion is for the view's format");
    let cases = [
        (plain(RGBA8), None),
        (swizzled(plain(RGBA8)), None),
        (converted(NV12), None),
        (converted(RGBA8), None),
        (decoded, None),
        (plain(NV12), missing),
        (plain(packed), missing),
        (plain(full), missing),
        (
            plain(vk::Format::R12X4G12X4B12X4A12X4_UNORM_4PACK16),
            missing,
        ),
        (plain(RGBA10X6), missing),
        (converted(RGBA10X6), None),
        (swizzled(converted(NV12)), mapped),
        (elsewhere, other),
    ];
    for (view, refusal) in cases {
        let expected = refusal.map_or(Ok(()), |reason| Err(ImageError::Invalid(reason)));
        assert_eq!(check_conversion(&view, false), expected, "{view:?}");
    }
}

#[test]
fn only_rgba10x6_is_sampled_plainly_with_its_feature() {
    let missing = ImageError::Invalid("sampled views in a YCbCr format need a conversion");
    let cases = [
        (RGBA10X6, Ok(())),
        (vk::Format::R12X4G12X4B12X4A12X4_UNORM_4PACK16, Err(missing)),
        (NV12, Err(missing)),
    ];
    for (format, expected) in cases {
        let view = ConvertedView {
            format,
            usage: SAMPLED,
            identity_swizzle: true,
            conversion: None,
        };
        assert_eq!(check_conversion(&view, true), expected, "{format:?}");
    }
}

#[test]
fn view_usages_are_the_images() {
    let copied = ImageFacts {
        usage: vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST,
        ..array()
    };
    let both = ImageFacts {
        usage: SAMPLED | vk::ImageUsageFlags::STORAGE,
        ..array()
    };
    let used = |usage| ImageViewDesc {
        usage: Some(usage),
        ..view(V::TYPE_2D, (0, 1), (0, 1))
    };
    let plain = view(V::TYPE_2D, (0, 1), (0, 1));
    check_all(&[
        (both, used(SAMPLED), None),
        (array(), used(vk::ImageUsageFlags::STORAGE), Some(USAGE)),
        (array(), used(vk::ImageUsageFlags::empty()), Some(USAGE)),
        (copied, plain, Some(USAGE)),
    ]);
}

#[test]
fn mutable_images_are_viewed_in_compatible_formats() {
    let mutable = |format| formatted(format, F::MUTABLE_FORMAT);
    let wide = vk::Format::R32G32B32A32_SFLOAT;
    let r8 = vk::Format::R8_UNORM;
    check_all(&[
        (
            mutable(RGBA8),
            viewed_as(vk::Format::R32_UINT, A::COLOR),
            None,
        ),
        (mutable(r8), viewed_as(wide, A::COLOR), Some(FORMAT)),
        (mutable(wide), viewed_as(r8, A::COLOR), Some(FORMAT)),
        (
            mutable(r8),
            viewed_as(vk::Format::A8_UNORM_KHR, A::COLOR),
            Some(FORMAT),
        ),
        (
            mutable(vk::Format::BC7_UNORM_BLOCK),
            viewed_as(vk::Format::R32G32B32A32_UINT, A::COLOR),
            Some(FORMAT),
        ),
        (
            mutable(NV12),
            viewed_as(vk::Format::R8G8_UNORM, A::PLANE_1),
            None,
        ),
        (mutable(NV12), viewed_as(r8, A::PLANE_1), Some(FORMAT)),
    ]);
}

#[test]
fn blocks_are_viewed_as_texels_of_their_size() {
    let flags = F::MUTABLE_FORMAT | F::BLOCK_TEXEL_VIEW_COMPATIBLE;
    let bc7 = formatted(vk::Format::BC7_UNORM_BLOCK, flags);
    let texels = vk::Format::R32G32B32A32_UINT;
    let ranged = |format, levels, layers| ImageViewDesc {
        format,
        ..view(V::TYPE_2D_ARRAY, levels, layers)
    };
    let one = (0, 1);
    let single_level = "a view of compressed blocks as texels has one level";
    let single = "the device views compressed blocks as texels one layer at a time";
    let (srgb, other_block) = (vk::Format::BC7_SRGB_BLOCK, vk::Format::BC5_UNORM_BLOCK);
    check_all(&[
        (bc7, ranged(texels, one, one), None),
        (bc7, ranged(texels, (2, REST), (11, REST)), None),
        (bc7, ranged(texels, (0, 2), one), Some(single_level)),
        (bc7, ranged(texels, one, (0, 2)), Some(single)),
        (bc7, ranged(vk::Format::R32G32_UINT, one, one), Some(FORMAT)),
        (bc7, ranged(srgb, (0, 3), (0, 12)), None),
        (bc7, ranged(other_block, one, one), Some(FORMAT)),
    ]);
    let layered = ViewSupport {
        block_layers: true,
        ..ALL_BUT_BLOCK_LAYERS
    };
    let single_level = ImageError::Invalid("a view of compressed blocks as texels has one level");
    assert_eq!(
        check_view(&bc7, &ranged(texels, one, (0, 2)), layered),
        Ok(())
    );
    assert_eq!(
        check_view(&bc7, &ranged(texels, (0, 2), one), layered),
        Err(single_level)
    );
}

#[test]
fn views_are_as_large_as_the_texels_they_read() {
    let sized = |format, width, height| ImageFacts {
        extent: vk::Extent3D {
            width,
            height,
            depth: 1,
        },
        ..formatted(format, F::empty())
    };
    let bc7 = sized(vk::Format::BC7_UNORM_BLOCK, 60, 20);
    let texels = vk::Format::R32G32B32A32_UINT;
    let nv12 = sized(NV12, 16, 16);
    let half_width = sized(vk::Format::G8_B8_R8_3PLANE_422_UNORM, 16, 16);
    let (r8, r8g8) = (vk::Format::R8_UNORM, vk::Format::R8G8_UNORM);
    let cases = [
        (array(), RGBA8, A::COLOR, 0, (16, 16)),
        (array(), RGBA8, A::COLOR, 2, (4, 4)),
        (bc7, bc7.format, A::COLOR, 0, (60, 20)),
        (bc7, texels, A::COLOR, 0, (15, 5)),
        // Level 1 is 30x10, and blocks it only partly fills count.
        (bc7, texels, A::COLOR, 1, (8, 3)),
        (nv12, NV12, A::COLOR, 0, (16, 16)),
        (nv12, r8, A::PLANE_0, 0, (16, 16)),
        (nv12, r8g8, A::PLANE_1, 0, (8, 8)),
        (half_width, r8, A::PLANE_2, 0, (8, 16)),
    ];
    for (image, format, aspect, level, (width, height)) in cases {
        let mut range = viewed_as(format, aspect).range;
        range.base_mip_level = level;
        assert_eq!(
            viewed_extent(&image, format, &range),
            vk::Extent3D {
                width,
                height,
                depth: 1
            },
            "{image:?} as {format:?}, level {level}"
        );
    }
}

#[test]
fn views_have_formats_their_usage_works_with() {
    use ash::vk::{FormatFeatureFlags2 as Features, ImageUsageFlags as U};
    let refusal = Err(ImageError::Invalid(
        "the device can't use the view's format as the view's usage says",
    ));
    let all = Features::SAMPLED_IMAGE
        | Features::STORAGE_IMAGE
        | Features::COLOR_ATTACHMENT
        | Features::DEPTH_STENCIL_ATTACHMENT;
    for (usage, feature) in [
        (U::SAMPLED, Features::SAMPLED_IMAGE),
        (U::STORAGE, Features::STORAGE_IMAGE),
        (U::COLOR_ATTACHMENT, Features::COLOR_ATTACHMENT),
        (
            U::DEPTH_STENCIL_ATTACHMENT,
            Features::DEPTH_STENCIL_ATTACHMENT,
        ),
    ] {
        assert_eq!(check_view_features(usage, feature), Ok(()), "{usage:?}");
        let others = all & !feature;
        assert_eq!(check_view_features(usage, others), refusal, "{usage:?}");
    }
    let linear = Features::LINEAR_COLOR_ATTACHMENT_NV;
    assert_eq!(check_view_features(U::COLOR_ATTACHMENT, linear), Ok(()));
    // Views aren't copied.
    let copied = U::TRANSFER_SRC | U::TRANSFER_DST | U::INPUT_ATTACHMENT;
    assert_eq!(check_view_features(copied, Features::empty()), Ok(()));
}
