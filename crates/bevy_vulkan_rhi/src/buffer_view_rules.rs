//! How many texels a buffer view may hold. No Vulkan calls.

use ash::vk;

use crate::descriptor::DescriptorError;

/// Bytes a view covers.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TexelRange {
    /// This many, which must be whole texels.
    Exactly(u64),
    /// This many to the buffer's end, of which the whole texels count.
    ToEnd(u64),
}

/// The first and last of each run of Vulkan 1.0's uncompressed color
/// formats that share a texel size, and that size in bytes.
const TEXEL_SIZES: [(vk::Format, vk::Format, u64); 19] = {
    use vk::Format as F;
    [
        (F::R4G4_UNORM_PACK8, F::R4G4_UNORM_PACK8, 1),
        (F::R4G4B4A4_UNORM_PACK16, F::A1R5G5B5_UNORM_PACK16, 2),
        (F::R8_UNORM, F::R8_SRGB, 1),
        (F::R8G8_UNORM, F::R8G8_SRGB, 2),
        (F::R8G8B8_UNORM, F::B8G8R8_SRGB, 3),
        (F::R8G8B8A8_UNORM, F::A2B10G10R10_SINT_PACK32, 4),
        (F::R16_UNORM, F::R16_SFLOAT, 2),
        (F::R16G16_UNORM, F::R16G16_SFLOAT, 4),
        (F::R16G16B16_UNORM, F::R16G16B16_SFLOAT, 6),
        (F::R16G16B16A16_UNORM, F::R16G16B16A16_SFLOAT, 8),
        (F::R32_UINT, F::R32_SFLOAT, 4),
        (F::R32G32_UINT, F::R32G32_SFLOAT, 8),
        (F::R32G32B32_UINT, F::R32G32B32_SFLOAT, 12),
        (F::R32G32B32A32_UINT, F::R32G32B32A32_SFLOAT, 16),
        (F::R64_UINT, F::R64_SFLOAT, 8),
        (F::R64G64_UINT, F::R64G64_SFLOAT, 16),
        (F::R64G64B64_UINT, F::R64G64B64_SFLOAT, 24),
        (F::R64G64B64A64_UINT, F::R64G64B64A64_SFLOAT, 32),
        (F::B10G11R11_UFLOAT_PACK32, F::E5B9G9R9_UFLOAT_PACK32, 4),
    ]
};

/// Bytes in a texel of `format`, or `None` for one [`TEXEL_SIZES`] lacks.
pub(crate) fn texel_size(format: vk::Format) -> Option<u64> {
    TEXEL_SIZES
        .iter()
        .find(|(first, last, _)| (*first..=*last).contains(&format))
        .map(|&(_, _, size)| size)
}

/// Checks a view of `range` as `format` holds whole texels, and at most
/// `max_elements` of them. Formats of unknown texel size pass.
pub(crate) fn check_texels(
    format: vk::Format,
    range: TexelRange,
    max_elements: u32,
) -> Result<(), DescriptorError> {
    let Some(size) = texel_size(format) else {
        return Ok(());
    };
    let bytes = match range {
        TexelRange::Exactly(bytes) if !bytes.is_multiple_of(size) => {
            return Err(DescriptorError::Invalid(
                "the view's range must be whole texels",
            ));
        }
        TexelRange::Exactly(bytes) | TexelRange::ToEnd(bytes) => bytes,
    };
    if bytes / size > u64::from(max_elements) {
        return Err(DescriptorError::Invalid(
            "the view holds more texels than maxTexelBufferElements",
        ));
    }
    Ok(())
}
