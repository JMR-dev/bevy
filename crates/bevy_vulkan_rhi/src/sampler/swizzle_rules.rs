//! Which of its format's components a YCbCr conversion reads. No Vulkan
//! calls.

use ash::vk;
use ash::vk::ComponentSwizzle as C;

use super::desc::SamplerError;
use super::YcbcrConversionDesc;
use crate::image::format::{chroma_divisor, needs_conversion, packs_full_chroma};

/// Checks the swizzle `desc` applies before converting gives its model the
/// components it converts. Its format is a UNORM one.
pub(super) fn check_swizzle(desc: &YcbcrConversionDesc<'_>) -> Result<(), SamplerError> {
    let [r, g, b, a] = named(desc.components);
    let downsampled = chroma_divisor(desc.format) != (1, 1);
    let swaps_at_most = g == C::G
        && matches!((r, b), (C::R, C::B) | (C::B, C::R))
        && matches!(a, C::A | C::ONE | C::ZERO);
    let converts = desc.model != vk::SamplerYcbcrModelConversion::RGB_IDENTITY;
    let bits = component_bits(desc.format);
    let depths = [r, g, b].map(|read| bits_of(read, bits));
    let all_present = depths.iter().all(|&depth| depth > 0);
    let narrow = desc.range == vk::SamplerYcbcrRange::ITU_NARROW;
    // A constant or a component the format lacks has no depth to be short of.
    let any_shallow = depths.iter().any(|depth| (1..DEEP).contains(depth));
    let rules = [
        (
            !downsampled || swaps_at_most,
            "downsampled chroma can only be swizzled by swapping red and blue",
        ),
        (
            !converts || all_present,
            "a YCbCr model converts red, green and blue the format has",
        ),
        (
            !narrow || !any_shallow,
            "narrow range colors have at least 8 bits",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(SamplerError::Invalid(reason)),
        None => Ok(()),
    }
}

/// What `components` reads for R, G, B and A, with identities spelled out.
fn named(components: vk::ComponentMapping) -> [C; 4] {
    let or_own = |read, own| if read == C::IDENTITY { own } else { read };
    [
        or_own(components.r, C::R),
        or_own(components.g, C::G),
        or_own(components.b, C::B),
        or_own(components.a, C::A),
    ]
}

/// How many of a texel's `bits` the component `read` has; none for a
/// constant.
fn bits_of(read: C, bits: [u8; 4]) -> u8 {
    let [r, g, b, a] = bits;
    match read {
        C::R => r,
        C::G => g,
        C::B => b,
        C::A => a,
        _ => 0,
    }
}

/// Stands for 8 bits or more, and for compressed components, which have no
/// fixed depth.
const DEEP: u8 = 8;

/// How many bits each of R, G, B and A has in `format`, a UNORM one: 0 for
/// one it lacks, and `DEEP` at most.
fn component_bits(format: vk::Format) -> [u8; 4] {
    use vk::Format as F;
    match format {
        F::R4G4_UNORM_PACK8 => [4, 4, 0, 0],
        F::R4G4B4A4_UNORM_PACK16
        | F::B4G4R4A4_UNORM_PACK16
        | F::A4R4G4B4_UNORM_PACK16
        | F::A4B4G4R4_UNORM_PACK16 => [4; 4],
        F::R5G6B5_UNORM_PACK16 | F::B5G6R5_UNORM_PACK16 => [5, 6, 5, 0],
        F::R5G5B5A1_UNORM_PACK16
        | F::B5G5R5A1_UNORM_PACK16
        | F::A1R5G5B5_UNORM_PACK16
        | F::A1B5G5R5_UNORM_PACK16_KHR => [5, 5, 5, 1],
        F::A2R10G10B10_UNORM_PACK32 | F::A2B10G10R10_UNORM_PACK32 => [DEEP, DEEP, DEEP, 2],
        F::A8_UNORM_KHR => [0, 0, 0, DEEP],
        F::R8_UNORM
        | F::R16_UNORM
        | F::R10X6_UNORM_PACK16
        | F::R12X4_UNORM_PACK16
        | F::BC4_UNORM_BLOCK
        | F::EAC_R11_UNORM_BLOCK => [DEEP, 0, 0, 0],
        F::R8G8_UNORM
        | F::R16G16_UNORM
        | F::R10X6G10X6_UNORM_2PACK16
        | F::R12X4G12X4_UNORM_2PACK16
        | F::BC5_UNORM_BLOCK
        | F::EAC_R11G11_UNORM_BLOCK => [DEEP, DEEP, 0, 0],
        F::R8G8B8_UNORM
        | F::B8G8R8_UNORM
        | F::R16G16B16_UNORM
        | F::BC1_RGB_UNORM_BLOCK
        | F::ETC2_R8G8B8_UNORM_BLOCK => [DEEP, DEEP, DEEP, 0],
        _ if needs_conversion(format) && !packs_full_chroma(format) => [DEEP, DEEP, DEEP, 0],
        _ => [DEEP; 4],
    }
}
