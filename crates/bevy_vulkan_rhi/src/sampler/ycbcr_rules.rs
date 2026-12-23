//! What a YCbCr conversion needs of its format. No Vulkan calls.

use ash::vk;
use ash::vk::FormatFeatureFlags2 as Features;

use super::desc::SamplerError;
use super::swizzle_rules::check_swizzle;
use super::YcbcrConversionDesc;
use crate::image::format::chroma_divisor;

/// Checks a device whose images of the format have `features`, over every
/// tiling, can make the conversion `desc` describes.
pub(super) fn check_conversion(
    desc: &YcbcrConversionDesc<'_>,
    features: Features,
) -> Result<(), SamplerError> {
    let midpoint = features.contains(Features::MIDPOINT_CHROMA_SAMPLES);
    let cosited = features.contains(Features::COSITED_CHROMA_SAMPLES);
    let linear = features.contains(Features::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER);
    let forceable = features.contains(
        Features::SAMPLED_IMAGE_YCBCR_CONVERSION_CHROMA_RECONSTRUCTION_EXPLICIT_FORCEABLE,
    );
    let (across, down) = chroma_divisor(desc.format);
    let located = |divisor: u32, location: vk::ChromaLocation| {
        let offered = if location == vk::ChromaLocation::COSITED_EVEN {
            cosited
        } else {
            midpoint
        };
        divisor == 1 || offered
    };
    let rules = [
        (
            is_unorm(desc.format),
            "YCbCr conversions need a UNORM format",
        ),
        (
            midpoint || cosited,
            "the device has no YCbCr conversion for the format",
        ),
        (
            located(across, desc.x_chroma_offset) && located(down, desc.y_chroma_offset),
            "the device doesn't offer the format's chroma at that location",
        ),
        (
            linear || desc.chroma_filter != vk::Filter::LINEAR,
            "the device can't filter the format's chroma linearly",
        ),
        (
            forceable || !desc.force_explicit_reconstruction,
            "the device can't force explicit reconstruction for the format",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(SamplerError::Invalid(reason)),
        None => check_swizzle(desc),
    }
}

/// Whether `format` is a color format of unsigned normalized values.
fn is_unorm(format: vk::Format) -> bool {
    is_ycbcr(format) || is_plain_unorm(format) || is_compressed_unorm(format)
}

/// Whether `format` is one of the YCbCr formats, which are all UNORM and
/// numbered together.
fn is_ycbcr(format: vk::Format) -> bool {
    use vk::Format as F;
    let core = F::G8B8G8R8_422_UNORM..=F::G16_B16_R16_3PLANE_444_UNORM;
    let two_plane_444 = F::G8_B8R8_2PLANE_444_UNORM..=F::G16_B16R16_2PLANE_444_UNORM;
    core.contains(&format) || two_plane_444.contains(&format)
}

fn is_plain_unorm(format: vk::Format) -> bool {
    use vk::Format as F;
    matches!(
        format,
        F::R4G4_UNORM_PACK8
            | F::R4G4B4A4_UNORM_PACK16
            | F::B4G4R4A4_UNORM_PACK16
            | F::A4R4G4B4_UNORM_PACK16
            | F::A4B4G4R4_UNORM_PACK16
            | F::R5G6B5_UNORM_PACK16
            | F::B5G6R5_UNORM_PACK16
            | F::R5G5B5A1_UNORM_PACK16
            | F::B5G5R5A1_UNORM_PACK16
            | F::A1R5G5B5_UNORM_PACK16
            | F::A1B5G5R5_UNORM_PACK16_KHR
            | F::A8_UNORM_KHR
            | F::R8_UNORM
            | F::R8G8_UNORM
            | F::R8G8B8_UNORM
            | F::B8G8R8_UNORM
            | F::R8G8B8A8_UNORM
            | F::B8G8R8A8_UNORM
            | F::A8B8G8R8_UNORM_PACK32
            | F::A2R10G10B10_UNORM_PACK32
            | F::A2B10G10R10_UNORM_PACK32
            | F::R16_UNORM
            | F::R16G16_UNORM
            | F::R16G16B16_UNORM
            | F::R16G16B16A16_UNORM
    )
}

fn is_compressed_unorm(format: vk::Format) -> bool {
    use vk::Format as F;
    matches!(
        format,
        F::BC1_RGB_UNORM_BLOCK
            | F::BC1_RGBA_UNORM_BLOCK
            | F::BC2_UNORM_BLOCK
            | F::BC3_UNORM_BLOCK
            | F::BC4_UNORM_BLOCK
            | F::BC5_UNORM_BLOCK
            | F::BC7_UNORM_BLOCK
            | F::ETC2_R8G8B8_UNORM_BLOCK
            | F::ETC2_R8G8B8A1_UNORM_BLOCK
            | F::ETC2_R8G8B8A8_UNORM_BLOCK
            | F::EAC_R11_UNORM_BLOCK
            | F::EAC_R11G11_UNORM_BLOCK
            | F::ASTC_4X4_UNORM_BLOCK
            | F::ASTC_5X4_UNORM_BLOCK
            | F::ASTC_5X5_UNORM_BLOCK
            | F::ASTC_6X5_UNORM_BLOCK
            | F::ASTC_6X6_UNORM_BLOCK
            | F::ASTC_8X5_UNORM_BLOCK
            | F::ASTC_8X6_UNORM_BLOCK
            | F::ASTC_8X8_UNORM_BLOCK
            | F::ASTC_10X5_UNORM_BLOCK
            | F::ASTC_10X6_UNORM_BLOCK
            | F::ASTC_10X8_UNORM_BLOCK
            | F::ASTC_10X10_UNORM_BLOCK
            | F::ASTC_12X10_UNORM_BLOCK
            | F::ASTC_12X12_UNORM_BLOCK
            | F::PVRTC1_2BPP_UNORM_BLOCK_IMG
            | F::PVRTC1_4BPP_UNORM_BLOCK_IMG
            | F::PVRTC2_2BPP_UNORM_BLOCK_IMG
            | F::PVRTC2_4BPP_UNORM_BLOCK_IMG
    )
}
