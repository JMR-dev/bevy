//! Unit tests for which components a YCbCr conversion reads.

use ash::vk;
use ash::vk::ComponentSwizzle as C;
use ash::vk::Format as F;
use ash::vk::FormatFeatureFlags2 as Features;
use ash::vk::SamplerYcbcrModelConversion as Model;

use super::desc::SamplerError;
use super::ycbcr_rules::check_conversion;
use super::YcbcrConversionDesc;

const NV12: F = F::G8_B8R8_2PLANE_420_UNORM;
const FULL_CHROMA: F = F::G8_B8R8_2PLANE_444_UNORM;
const OWN: [C; 4] = [C::IDENTITY; 4];

/// A full range conversion of `format` whose R, G, B and A are `swizzle`.
fn swizzled(format: F, swizzle: [C; 4]) -> YcbcrConversionDesc<'static> {
    let [r, g, b, a] = swizzle;
    YcbcrConversionDesc {
        components: vk::ComponentMapping { r, g, b, a },
        range: vk::SamplerYcbcrRange::ITU_FULL,
        chroma_filter: vk::Filter::NEAREST,
        ..YcbcrConversionDesc::new("swizzled", format)
    }
}

/// Checks each conversion, on a device that offers what they need, against
/// the reason it should be refused for.
fn assert_checked(cases: &[(YcbcrConversionDesc<'_>, Option<&'static str>)]) {
    for (desc, refusal) in cases {
        let expected = refusal.map_or(Ok(()), |reason| Err(SamplerError::Invalid(reason)));
        let checked = check_conversion(desc, Features::MIDPOINT_CHROMA_SAMPLES);
        assert_eq!(checked, expected, "{desc:?}");
    }
}

#[test]
fn downsampled_chroma_only_swaps() {
    let refused = Some("downsampled chroma can only be swizzled by swapping red and blue");
    let mut cases = vec![(swizzled(FULL_CHROMA, [C::G, C::B, C::R, C::IDENTITY]), None)];
    for format in [NV12, F::G8B8G8R8_422_UNORM] {
        cases.extend([
            (swizzled(format, OWN), None),
            (swizzled(format, [C::R, C::G, C::B, C::A]), None),
            (swizzled(format, [C::B, C::G, C::R, C::ONE]), None),
            (swizzled(format, [C::B, C::IDENTITY, C::R, C::ZERO]), None),
            (swizzled(format, [C::G, C::G, C::B, C::A]), refused),
            (swizzled(format, [C::R, C::R, C::B, C::A]), refused),
            (swizzled(format, [C::R, C::G, C::G, C::A]), refused),
            (swizzled(format, [C::B, C::G, C::B, C::A]), refused),
            (swizzled(format, [C::R, C::G, C::R, C::A]), refused),
            (swizzled(format, [C::R, C::G, C::B, C::R]), refused),
        ]);
    }
    assert_checked(&cases);
}

#[test]
fn narrow_ranges_need_eight_bits() {
    let refused = Some("narrow range colors have at least 8 bits");
    let narrow = |format, swizzle| YcbcrConversionDesc {
        range: vk::SamplerYcbcrRange::ITU_NARROW,
        ..swizzled(format, swizzle)
    };
    let of_alpha = [C::A, C::G, C::B, C::A];
    assert_checked(&[
        (narrow(NV12, OWN), None),
        (narrow(F::R8G8B8A8_UNORM, OWN), None),
        (narrow(F::R16G16B16A16_UNORM, OWN), None),
        (narrow(F::BC7_UNORM_BLOCK, OWN), None),
        (narrow(F::R4G4B4A4_UNORM_PACK16, OWN), refused),
        (narrow(F::R5G6B5_UNORM_PACK16, OWN), refused),
        (narrow(F::A1R5G5B5_UNORM_PACK16, OWN), refused),
        (narrow(F::A2B10G10R10_UNORM_PACK32, OWN), None),
        (narrow(F::A2B10G10R10_UNORM_PACK32, of_alpha), refused),
        (swizzled(F::R5G6B5_UNORM_PACK16, OWN), None),
        (swizzled(F::A2B10G10R10_UNORM_PACK32, of_alpha), None),
    ]);
}

#[test]
fn converted_colors_come_from_the_format() {
    let refused = Some("a YCbCr model converts red, green and blue the format has");
    let unconverted = |desc| YcbcrConversionDesc {
        model: Model::RGB_IDENTITY,
        ..desc
    };
    let of_red = [C::R, C::R, C::R, C::ONE];
    let constant = [C::R, C::ZERO, C::B, C::A];
    assert_checked(&[
        (swizzled(F::R8G8B8A8_UNORM, OWN), None),
        (swizzled(F::R8G8B8A8_UNORM, [C::A, C::G, C::B, C::R]), None),
        (swizzled(F::R8G8B8A8_UNORM, constant), refused),
        (
            swizzled(F::R8G8B8A8_UNORM, [C::ONE, C::G, C::B, C::A]),
            refused,
        ),
        (unconverted(swizzled(F::R8G8B8A8_UNORM, constant)), None),
        (swizzled(F::R8_UNORM, OWN), refused),
        (swizzled(F::R8_UNORM, of_red), None),
        (unconverted(swizzled(F::R8_UNORM, OWN)), None),
        (swizzled(F::R8G8_UNORM, OWN), refused),
        (swizzled(F::A8_UNORM_KHR, OWN), refused),
        (swizzled(F::BC4_UNORM_BLOCK, OWN), refused),
        (swizzled(F::BC5_UNORM_BLOCK, OWN), refused),
        (swizzled(F::BC7_UNORM_BLOCK, OWN), None),
        (swizzled(F::R5G6B5_UNORM_PACK16, OWN), None),
        (
            swizzled(F::R5G6B5_UNORM_PACK16, [C::A, C::G, C::B, C::A]),
            refused,
        ),
        (swizzled(FULL_CHROMA, OWN), None),
        (swizzled(FULL_CHROMA, [C::A, C::G, C::B, C::A]), refused),
        (
            swizzled(
                F::R10X6G10X6B10X6A10X6_UNORM_4PACK16,
                [C::A, C::G, C::B, C::A],
            ),
            None,
        ),
    ]);
}
