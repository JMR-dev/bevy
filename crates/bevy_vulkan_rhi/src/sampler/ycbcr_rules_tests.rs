//! Unit tests for what a YCbCr conversion needs of its format.

use ash::vk;
use ash::vk::ChromaLocation as Location;
use ash::vk::FormatFeatureFlags2 as Features;

use super::desc::SamplerError;
use super::ycbcr_rules::check_conversion;
use super::YcbcrConversionDesc;

const MIDPOINT: Features = Features::MIDPOINT_CHROMA_SAMPLES;
const COSITED: Features = Features::COSITED_CHROMA_SAMPLES;
const NV12: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
const NO_LOCATION: &str = "the device doesn't offer the format's chroma at that location";

/// A nearest-filtered conversion of `format` with chroma at `x` and `y`.
fn nearest(format: vk::Format, x: Location, y: Location) -> YcbcrConversionDesc<'static> {
    YcbcrConversionDesc {
        x_chroma_offset: x,
        y_chroma_offset: y,
        chroma_filter: vk::Filter::NEAREST,
        ..YcbcrConversionDesc::new("test", format)
    }
}

#[test]
fn values_vulkan_doesnt_define_are_refused() {
    let plain = nearest(NV12, Location::MIDPOINT, Location::MIDPOINT);
    let mut swizzled = plain;
    swizzled.components.a = vk::ComponentSwizzle::from_raw(7);
    let descs = [
        swizzled,
        YcbcrConversionDesc {
            model: vk::SamplerYcbcrModelConversion::from_raw(5),
            ..plain
        },
        YcbcrConversionDesc {
            range: vk::SamplerYcbcrRange::from_raw(2),
            ..plain
        },
        YcbcrConversionDesc {
            x_chroma_offset: Location::from_raw(2),
            ..plain
        },
        YcbcrConversionDesc {
            y_chroma_offset: Location::from_raw(-1),
            ..plain
        },
        YcbcrConversionDesc {
            chroma_filter: vk::Filter::from_raw(99),
            ..plain
        },
    ];
    for desc in descs {
        assert_eq!(
            check_conversion(&desc, MIDPOINT | COSITED),
            Err(SamplerError::Invalid(
                "a model, range or other value isn't one conversions have"
            )),
            "{desc:?}"
        );
    }
}

#[test]
fn formats_are_unorm() {
    use vk::Format as F;
    let check = |format| {
        let desc = nearest(format, Location::MIDPOINT, Location::MIDPOINT);
        check_conversion(&desc, MIDPOINT)
    };
    for format in [
        F::R8G8B8A8_UNORM,
        F::BC7_UNORM_BLOCK,
        F::G8B8G8R8_422_UNORM,
        F::R10X6G10X6B10X6A10X6_UNORM_4PACK16,
        F::G16_B16_R16_3PLANE_444_UNORM,
        F::G8_B8R8_2PLANE_444_UNORM,
        F::G16_B16R16_2PLANE_444_UNORM,
    ] {
        assert_eq!(check(format), Ok(()), "{format:?}");
    }
    for format in [
        F::UNDEFINED,
        F::R8G8B8A8_SRGB,
        F::R8G8B8A8_SNORM,
        F::R8G8B8A8_UINT,
        F::R32G32B32A32_SFLOAT,
        F::BC7_SRGB_BLOCK,
    ] {
        assert_eq!(
            check(format),
            Err(SamplerError::Invalid(
                "YCbCr conversions need a UNORM format"
            )),
            "{format:?}"
        );
    }
}

#[test]
fn chroma_sits_where_the_device_offers_it() {
    let nv16 = vk::Format::G8_B8R8_2PLANE_422_UNORM;
    let full = vk::Format::G8_B8R8_2PLANE_444_UNORM;
    let (mid, even) = (Location::MIDPOINT, Location::COSITED_EVEN);
    let refused = Err(SamplerError::Invalid(NO_LOCATION));
    let cases = [
        (nearest(NV12, mid, mid), MIDPOINT, Ok(())),
        (nearest(NV12, even, even), COSITED, Ok(())),
        (nearest(NV12, even, mid), MIDPOINT | COSITED, Ok(())),
        (nearest(NV12, mid, mid), COSITED, refused),
        (nearest(NV12, even, even), MIDPOINT, refused),
        (nearest(NV12, even, mid), COSITED, refused),
        // 4:2:2 chroma isn't downsampled vertically, nor 4:4:4 at all.
        (nearest(nv16, even, mid), COSITED, Ok(())),
        (nearest(nv16, mid, even), COSITED, refused),
        (nearest(full, mid, mid), COSITED, Ok(())),
    ];
    for (desc, features, expected) in cases {
        assert_eq!(
            check_conversion(&desc, features),
            expected,
            "{desc:?} with {features:?}"
        );
    }
}

#[test]
fn the_format_needs_some_chroma_support() {
    let desc = nearest(
        vk::Format::R8G8B8A8_UNORM,
        Location::MIDPOINT,
        Location::MIDPOINT,
    );
    assert_eq!(
        check_conversion(&desc, Features::SAMPLED_IMAGE),
        Err(SamplerError::Invalid(
            "the device has no YCbCr conversion for the format"
        ))
    );
}

#[test]
fn filtering_and_reconstruction_need_their_features() {
    let plain = nearest(NV12, Location::MIDPOINT, Location::MIDPOINT);
    let linear = YcbcrConversionDesc {
        chroma_filter: vk::Filter::LINEAR,
        ..plain
    };
    let explicit = YcbcrConversionDesc {
        force_explicit_reconstruction: true,
        ..plain
    };
    let cases = [
        (
            linear,
            Features::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER,
            "the device can't filter the format's chroma linearly",
        ),
        (
            explicit,
            Features::SAMPLED_IMAGE_YCBCR_CONVERSION_CHROMA_RECONSTRUCTION_EXPLICIT_FORCEABLE,
            "the device can't force explicit reconstruction for the format",
        ),
    ];
    for (desc, needed, reason) in cases {
        assert_eq!(check_conversion(&desc, MIDPOINT | needed), Ok(()));
        assert_eq!(
            check_conversion(&desc, MIDPOINT),
            Err(SamplerError::Invalid(reason))
        );
    }
}
