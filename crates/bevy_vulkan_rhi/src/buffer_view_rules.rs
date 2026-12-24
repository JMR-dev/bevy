//! How many texels a buffer view may hold. No Vulkan calls.

use ash::vk;

use crate::capabilities::format_info::format_info;
use crate::descriptor::DescriptorError;

/// Bytes a view covers.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TexelRange {
    /// This many, which must be whole texels.
    Exactly(u64),
    /// This many to the buffer's end, of which the whole texels count.
    ToEnd(u64),
}

/// Checks a view of `range` as `format` holds whole texels, and at most
/// `max_elements` of them.
pub(crate) fn check_texels(
    format: vk::Format,
    range: TexelRange,
    max_elements: u32,
) -> Result<(), DescriptorError> {
    let info = format_info(format).ok_or(DescriptorError::Invalid(
        "the format's texel size isn't known",
    ))?;
    let block_size = u64::from(info.block_size);
    let bytes = match range {
        TexelRange::Exactly(bytes) if !bytes.is_multiple_of(block_size) => {
            return Err(DescriptorError::Invalid(
                "the view's range must be whole texels",
            ));
        }
        TexelRange::Exactly(bytes) | TexelRange::ToEnd(bytes) => bytes,
    };
    let texels_per_block: u64 = info.block_extent.map(u64::from).iter().product();
    if (bytes / block_size).saturating_mul(texels_per_block) > u64::from(max_elements) {
        return Err(DescriptorError::Invalid(
            "the view holds more texels than maxTexelBufferElements",
        ));
    }
    Ok(())
}
