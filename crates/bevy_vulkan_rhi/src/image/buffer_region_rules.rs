//! What copies between a buffer and an image must agree on with both. No Vulkan
//! calls.

use ash::vk;

use super::format::aspects;
use super::host_copy_rules::one_aspect;
use super::region_rules::{block_extent, check_box, named_layers, rows_are_blocks, rows_hold};
use super::shape_rules::first_broken;
use super::transfer_rules::plane_format;
use super::view_rules::ImageFacts;
use super::{Image, ImageError};
use crate::capabilities::format_info::format_info;

impl Image {
    /// Checks each of `regions` lies in the image and in a buffer of `size`
    /// bytes. `all_left` allows [`vk::REMAINING_ARRAY_LAYERS`].
    pub(crate) fn check_buffer_copies(
        &self,
        size: u64,
        regions: &[vk::BufferImageCopy],
        all_left: bool,
    ) -> Result<(), ImageError> {
        let image = self.facts();
        regions
            .iter()
            .try_for_each(|region| check_buffer_copy(&image, size, region, all_left))
    }
}

pub(super) fn check_buffer_copy(
    image: &ImageFacts<'_>,
    buffer_size: u64,
    region: &vk::BufferImageCopy,
    all_left: bool,
) -> Result<(), ImageError> {
    let place = region.image_subresource;
    let layers = named_layers(image, place, all_left)?;
    first_broken(&[(
        one_aspect(image.format, place.aspect_mask),
        "a copy with a buffer moves one aspect of the image's format",
    )])?;
    check_box(image, place, region.image_offset, region.image_extent)?;
    let texel = texel_size(image.format, place.aspect_mask).ok_or(ImageError::Invalid(
        "the size of the image's texels isn't known",
    ))?;
    check_rows(image.format, texel, region)?;
    let end = end_in_buffer(image.format, texel, layers, region);
    first_broken(&[
        (
            region
                .buffer_offset
                .is_multiple_of(offset_alignment(image.format, texel)),
            "the region's buffer offset isn't a multiple of its texels' size, or 4 for depth and \
             stencil",
        ),
        (
            end.is_some_and(|end| end <= buffer_size),
            "the region runs past the end of the buffer",
        ),
    ])
}

/// Checks the rows `region` has in the buffer, of blocks of `texel` bytes.
fn check_rows(
    format: vk::Format,
    texel: u64,
    region: &vk::BufferImageCopy,
) -> Result<(), ImageError> {
    let (length, height) = (region.buffer_row_length, region.buffer_image_height);
    let row_blocks = u64::from(length / block_extent(format).width);
    let longest_row = u64::from(i32::MAX.unsigned_abs());
    first_broken(&[
        (
            rows_hold(length, height, region.image_extent),
            "the region's rows would overlap in the buffer",
        ),
        (
            rows_are_blocks(length, height, format),
            "the buffer's rows and images aren't whole blocks",
        ),
        (
            row_blocks.saturating_mul(texel) <= longest_row,
            "a row in the buffer takes less than 2 GiB",
        ),
    ])
}

/// Bytes that a texel or block of `format`'s `aspect` takes in a buffer.
fn texel_size(format: vk::Format, aspect: vk::ImageAspectFlags) -> Option<u64> {
    let depth_of_16_bits = matches!(
        format,
        vk::Format::D16_UNORM | vk::Format::D16_UNORM_S8_UINT
    );
    match aspect {
        vk::ImageAspectFlags::STENCIL => Some(1),
        vk::ImageAspectFlags::DEPTH if depth_of_16_bits => Some(2),
        vk::ImageAspectFlags::DEPTH => Some(4),
        _ => {
            let copied = plane_format(format, aspect).unwrap_or(format);
            format_info(copied).map(|info| u64::from(info.block_size))
        }
    }
}

/// What offsets in a buffer are multiples of, for texels of `texel` bytes.
fn offset_alignment(format: vk::Format, texel: u64) -> u64 {
    let deep = vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
    if aspects(format).intersects(deep) {
        4
    } else {
        texel
    }
}

/// Where the last byte that `region` moves for each of `layers` ends in the
/// buffer, if that fits 64 bits. The region is one that lies in its image.
fn end_in_buffer(
    format: vk::Format,
    texel: u64,
    layers: u32,
    region: &vk::BufferImageCopy,
) -> Option<u64> {
    let extent = region.image_extent;
    let block = block_extent(format);
    let or_tight = |stride: u32, size: u32| if stride == 0 { size } else { stride };
    let row_length = or_tight(region.buffer_row_length, extent.width);
    let image_height = or_tight(region.buffer_image_height, extent.height);
    let across = |texels: u32| u64::from(texels.div_ceil(block.width));
    let down = |texels: u32| u64::from(texels.div_ceil(block.height));

    let images = u64::from(layers) * u64::from(extent.depth.div_ceil(block.depth));
    let full_images = images.checked_sub(1)?.checked_mul(down(image_height))?;
    let full_rows = full_images.checked_add(down(extent.height).checked_sub(1)?)?;
    let blocks = full_rows
        .checked_mul(across(row_length))?
        .checked_add(across(extent.width))?;
    region.buffer_offset.checked_add(blocks.checked_mul(texel)?)
}
