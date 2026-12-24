//! Tests that copies with buffers lie in the buffer and the image.

use ash::vk;
use ash::vk::Format as F;
use ash::vk::ImageAspectFlags as A;

use super::buffer_region_rules::check_buffer_copy;
use super::region_rules_tests::{image, refusal};

const LAYERS: &str = "the region's layers aren't all in the image";
const ASPECT: &str = "a copy with a buffer moves one aspect of the image's format";
const OUTSIDE: &str = "the region is empty or runs outside its mip level";
const BLOCKS: &str = "the region doesn't start and end on whole blocks";
const OVERLAP: &str = "the region's rows would overlap in the buffer";
const BLOCK_ROWS: &str = "the buffer's rows and images aren't whole blocks";
const LONG_ROW: &str = "a row in the buffer takes less than 2 GiB";
const ALIGNMENT: &str =
    "the region's buffer offset isn't a multiple of its texels' size, or 4 for \
                         depth and stencil";
const PAST_END: &str = "the region runs past the end of the buffer";

/// A region of the first level's first layer.
fn region(aspect: A, [width, height, depth]: [u32; 3]) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: aspect,
            layer_count: 1,
            ..Default::default()
        },
        image_extent: vk::Extent3D {
            width,
            height,
            depth,
        },
        ..Default::default()
    }
}

/// Why copying `region` between `size` bytes and an image of `extent` in
/// `format`, with 3 levels and 2 layers unless it is deep, is refused.
fn problem(
    (format, extent): (F, [u32; 3]),
    size: u64,
    region: &vk::BufferImageCopy,
) -> Option<&'static str> {
    refusal(check_buffer_copy(
        &image(format, extent),
        size,
        region,
        false,
    ))
}

#[test]
fn buffers_hold_all_of_a_region() {
    let color = A::COLOR;
    let whole = region(color, [16, 16, 1]);
    let both_layers = vk::BufferImageCopy {
        image_subresource: vk::ImageSubresourceLayers {
            layer_count: 2,
            ..whole.image_subresource
        },
        ..whole
    };
    let spaced = vk::BufferImageCopy {
        buffer_row_length: 20,
        buffer_image_height: 18,
        ..both_layers
    };
    let moved = vk::BufferImageCopy {
        buffer_offset: 64,
        ..whole
    };
    let flat = [16, 16, 1];
    let deep = [8, 8, 4];
    for (format, extent, region, bytes) in [
        (F::R8G8B8A8_UNORM, flat, whole, 16 * 16 * 4),
        (F::R8G8B8A8_UNORM, flat, moved, 64 + 16 * 16 * 4),
        (F::R8G8B8A8_UNORM, flat, both_layers, 2 * 16 * 16 * 4),
        // The last row ends with its texels, not with its length.
        (F::R8G8B8A8_UNORM, flat, spaced, ((18 + 15) * 20 + 16) * 4),
        (F::BC1_RGBA_UNORM_BLOCK, flat, whole, 4 * 4 * 8),
        (F::R8_UNORM, deep, region(color, [8, 8, 4]), 8 * 8 * 4),
        (F::D16_UNORM_S8_UINT, flat, region(A::DEPTH, flat), 512),
        (F::D16_UNORM_S8_UINT, flat, region(A::STENCIL, flat), 256),
        (F::D24_UNORM_S8_UINT, flat, region(A::DEPTH, flat), 1024),
        (F::D32_SFLOAT_S8_UINT, flat, region(A::DEPTH, flat), 1024),
        (
            F::G8_B8R8_2PLANE_420_UNORM,
            flat,
            region(A::PLANE_1, [8, 8, 1]),
            8 * 8 * 2,
        ),
    ] {
        let image = (format, extent);
        assert_eq!(problem(image, bytes, &region), None, "{format:?}");
        let short = problem(image, bytes - 1, &region);
        assert_eq!(short, Some(PAST_END), "{format:?}");
    }
}

#[test]
fn a_region_too_large_for_64_bits_is_past_the_end() {
    let whole = region(A::COLOR, [16, 16, 1]);
    let far = vk::BufferImageCopy {
        buffer_offset: u64::MAX - 3,
        ..whole
    };
    let found = problem((F::R8G8B8A8_UNORM, [16, 16, 1]), u64::MAX, &far);
    assert_eq!(found, Some(PAST_END));
}

#[test]
fn regions_lie_in_the_image() {
    let place = |level, layer, layers| vk::ImageSubresourceLayers {
        aspect_mask: A::COLOR,
        mip_level: level,
        base_array_layer: layer,
        layer_count: layers,
    };
    let no_level = Some("the image has no such mip level");
    for (subresource, offset, extent, expected) in [
        (place(0, 0, 1), (0, 0, 0), [16, 16, 1], None),
        (place(1, 1, 1), (4, 0, 0), [4, 8, 1], None),
        (place(3, 0, 1), (0, 0, 0), [1, 1, 1], no_level),
        (place(0, 1, 2), (0, 0, 0), [1, 1, 1], Some(LAYERS)),
        (place(0, 0, 0), (0, 0, 0), [1, 1, 1], Some(LAYERS)),
        (place(0, u32::MAX, 2), (0, 0, 0), [1, 1, 1], Some(LAYERS)),
        (place(1, 0, 1), (0, 0, 0), [16, 8, 1], Some(OUTSIDE)),
        (place(0, 0, 1), (8, 0, 0), [9, 1, 1], Some(OUTSIDE)),
        (place(0, 0, 1), (-1, 0, 0), [1, 1, 1], Some(OUTSIDE)),
        (place(0, 0, 1), (0, 0, 1), [1, 1, 1], Some(OUTSIDE)),
        (place(0, 0, 1), (0, 0, 0), [1, 1, 2], Some(OUTSIDE)),
        (place(0, 0, 1), (0, 0, 0), [1, 0, 1], Some(OUTSIDE)),
    ] {
        let (x, y, z) = offset;
        let region = vk::BufferImageCopy {
            image_subresource: subresource,
            image_offset: vk::Offset3D { x, y, z },
            ..region(A::COLOR, extent)
        };
        let found = problem((F::R8G8B8A8_UNORM, [16, 16, 1]), 1 << 20, &region);
        assert_eq!(found, expected, "{region:?}");
    }
}

#[test]
fn the_rest_of_the_layers_needs_maintenance5() {
    let mut rest = region(A::COLOR, [16, 16, 1]);
    rest.image_subresource.layer_count = vk::REMAINING_ARRAY_LAYERS;
    let layered = image(F::R8_UNORM, [16, 16, 1]);
    let bytes = 2 * 16 * 16;
    let copied = |size, all_left| refusal(check_buffer_copy(&layered, size, &rest, all_left));
    assert_eq!(copied(bytes, false), Some(LAYERS));
    assert_eq!(copied(bytes, true), None);
    assert_eq!(copied(bytes - 1, true), Some(PAST_END));
}

#[test]
fn regions_name_one_aspect() {
    let flat = [16, 16, 1];
    for (format, aspect, extent, expected) in [
        (F::D24_UNORM_S8_UINT, A::DEPTH, flat, None),
        (
            F::D24_UNORM_S8_UINT,
            A::DEPTH | A::STENCIL,
            flat,
            Some(ASPECT),
        ),
        (F::D24_UNORM_S8_UINT, A::COLOR, flat, Some(ASPECT)),
        (F::R8_UNORM, A::empty(), flat, Some(ASPECT)),
        (F::G8_B8R8_2PLANE_420_UNORM, A::COLOR, flat, Some(ASPECT)),
        (F::G8_B8R8_2PLANE_420_UNORM, A::PLANE_0, flat, None),
        // The chroma plane has half the size.
        (F::G8_B8R8_2PLANE_420_UNORM, A::PLANE_1, flat, Some(OUTSIDE)),
    ] {
        let found = problem((format, flat), 1 << 20, &region(aspect, extent));
        assert_eq!(found, expected, "{aspect:?} of {format:?}");
    }
}

#[test]
fn compressed_regions_are_whole_blocks() {
    let blocks = F::BC1_RGBA_UNORM_BLOCK;
    // The second level is 6 texels wide: a block and a half.
    let extent = [12, 12, 1];
    for (level, x, width, expected) in [
        (0, 4, 8, None),
        (0, 2, 4, Some(BLOCKS)),
        (0, 0, 6, Some(BLOCKS)),
        (1, 0, 6, None),
        (1, 4, 2, None),
        (1, 0, 5, Some(BLOCKS)),
    ] {
        let mut region = region(A::COLOR, [width, 4, 1]);
        region.image_subresource.mip_level = level;
        region.image_offset.x = x;
        let found = problem((blocks, extent), 1 << 20, &region);
        assert_eq!(found, expected, "{width} from {x} in level {level}");
    }
}

#[test]
fn rows_and_offsets_fit_the_texels() {
    let blocks = F::BC1_RGBA_UNORM_BLOCK;
    let rgba8 = F::R8G8B8A8_UNORM;
    let whole = [16, 16, 1];
    let longest = i32::MAX.unsigned_abs();
    for (format, aspect, (offset, length, height), expected) in [
        (rgba8, A::COLOR, (4, 16, 16), None),
        (rgba8, A::COLOR, (2, 0, 0), Some(ALIGNMENT)),
        (rgba8, A::COLOR, (0, 15, 0), Some(OVERLAP)),
        (rgba8, A::COLOR, (0, 0, 15), Some(OVERLAP)),
        (rgba8, A::COLOR, (0, longest / 4 + 1, 0), Some(LONG_ROW)),
        (blocks, A::COLOR, (8, 20, 20), None),
        (blocks, A::COLOR, (4, 0, 0), Some(ALIGNMENT)),
        (blocks, A::COLOR, (0, 18, 0), Some(BLOCK_ROWS)),
        (blocks, A::COLOR, (0, 0, 18), Some(BLOCK_ROWS)),
        (F::D16_UNORM, A::DEPTH, (4, 0, 0), None),
        (F::D16_UNORM, A::DEPTH, (2, 0, 0), Some(ALIGNMENT)),
        (F::S8_UINT, A::STENCIL, (1, 0, 0), Some(ALIGNMENT)),
        (F::R8_UNORM, A::COLOR, (1, 0, 0), None),
    ] {
        let region = vk::BufferImageCopy {
            buffer_offset: offset,
            buffer_row_length: length,
            buffer_image_height: height,
            ..region(aspect, whole)
        };
        let found = problem((format, whole), 1 << 40, &region);
        assert_eq!(
            found, expected,
            "{format:?} at {offset}, {length} by {height}"
        );
    }
}
