//! Rules for NVIDIA's memory decompression (`VK_NV_memory_decompression`):
//! where regions sit, how big they are, and which method each uses. No
//! Vulkan calls.

use ash::vk;
use ash::vk::MemoryDecompressionMethodFlagsNV as Method;

use super::CommandError;

/// Bytes in a `VkDecompressMemoryRegionNV`.
pub(crate) const REGION: u32 = 40;
/// The most a `GDeflate` 1.0 region may decompress to.
pub(crate) const MAX_GDEFLATE_OUTPUT: u64 = 65_536;

/// Checks each region: addresses on 4 bytes, non-empty sizes, one
/// `supported` method, `GDeflate`'s output limit, and no overlap.
pub(crate) fn check_regions(
    regions: &[vk::DecompressMemoryRegionNV],
    supported: Method,
) -> Result<(), CommandError> {
    if regions.is_empty() {
        return Err(CommandError::Invalid("a decompression has a region"));
    }
    regions
        .iter()
        .try_for_each(|region| check_region(region, supported))
}

fn check_region(
    region: &vk::DecompressMemoryRegionNV,
    supported: Method,
) -> Result<(), CommandError> {
    if !region.src_address.is_multiple_of(4) || !region.dst_address.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "decompression addresses start on 4 bytes",
        ));
    }
    if region.compressed_size == 0 || region.decompressed_size == 0 {
        return Err(CommandError::Invalid("decompression regions aren't empty"));
    }
    let method = region.decompression_method;
    if method.as_raw().count_ones() != 1 || !supported.contains(method) {
        return Err(CommandError::Invalid(
            "a region names one method decompressionMethods lists",
        ));
    }
    if method == Method::GDEFLATE_1_0 && region.decompressed_size > MAX_GDEFLATE_OUTPUT {
        return Err(CommandError::Invalid(
            "a GDeflate 1.0 region decompresses to at most 65536 bytes",
        ));
    }
    let source = (region.src_address, region.compressed_size);
    let destination = (region.dst_address, region.decompressed_size);
    if overlaps(source, destination) {
        return Err(CommandError::Invalid(
            "a region's source and destination don't overlap",
        ));
    }
    Ok(())
}

/// Whether two `(start, size)` ranges share a byte.
fn overlaps((a, a_size): (u64, u64), (b, b_size): (u64, u64)) -> bool {
    a < b.saturating_add(b_size) && b < a.saturating_add(a_size)
}

/// Checks indirect region commands and their count start on 4 bytes, and
/// commands are a whole region apart.
pub(crate) fn check_indirect_regions(
    commands: vk::DeviceAddress,
    count: vk::DeviceAddress,
    stride: u32,
) -> Result<(), CommandError> {
    if !commands.is_multiple_of(4) || !count.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "indirect decompression commands and their count start on 4 bytes",
        ));
    }
    if !stride.is_multiple_of(4) || stride < REGION {
        return Err(CommandError::Misaligned(
            "the stride is a multiple of 4 holding a whole region",
        ));
    }
    Ok(())
}
