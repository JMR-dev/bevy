//! Tests that the regions of copies, blits and resolves lie in both images.

use ash::vk;
use ash::vk::Format as F;
use ash::vk::ImageAspectFlags as A;

use super::image_region_rules::{check_blit_region, check_copy_region, check_resolve_region};
use super::region_rules_tests::{image, refusal};
use super::view_rules::ImageFacts;

const RGBA8: F = F::R8G8B8A8_UNORM;
const LAYERS: &str = "the region's layers aren't all in the image";
const OUTSIDE: &str = "the region is empty or runs outside its mip level";
const BLOCKS: &str = "the region doesn't start and end on whole blocks";
const COPY_COUNT: &str = "a copy reads as many layers or slices as it writes";
const COPY_DEPTH: &str =
    "only copies between 3D images, or a 3D and a 2D one, are deeper than a texel";
const BLIT_OUTSIDE: &str = "a blitted region runs outside its mip level";
const BLIT_ASPECTS: &str = "a blit names the same aspects of both images";

/// Layers of the first level.
fn layers(aspect: A, first: u32, count: u32) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers {
        aspect_mask: aspect,
        mip_level: 0,
        base_array_layer: first,
        layer_count: count,
    }
}

fn at([x, y, z]: [i32; 3]) -> vk::Offset3D {
    vk::Offset3D { x, y, z }
}

fn extent([width, height, depth]: [u32; 3]) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth,
    }
}

fn line(width: u32) -> ImageFacts<'static> {
    ImageFacts {
        image_type: vk::ImageType::TYPE_1D,
        ..image(RGBA8, [width, 1, 1])
    }
}

fn copy_problem(
    src: &ImageFacts<'_>,
    dst: &ImageFacts<'_>,
    region: &vk::ImageCopy2<'_>,
) -> Option<&'static str> {
    refusal(check_copy_region((src, dst), region, false))
}

#[test]
fn copies_lie_in_both_images() {
    let small = image(RGBA8, [16, 16, 1]);
    let large = image(RGBA8, [32, 32, 1]);
    let one = layers(A::COLOR, 0, 1);
    let both = layers(A::COLOR, 0, 2);
    let second = layers(A::COLOR, 1, 1);
    for (from, to, dst_offset, size, expected) in [
        (one, second, [16, 16, 0], [16, 16, 1], None),
        (both, both, [0, 0, 0], [16, 16, 1], None),
        (both, one, [0, 0, 0], [16, 16, 1], Some(COPY_COUNT)),
        (one, both, [0, 0, 0], [16, 16, 1], Some(COPY_COUNT)),
        (one, layers(A::COLOR, 2, 1), [0; 3], [1; 3], Some(LAYERS)),
        (one, one, [17, 0, 0], [16, 16, 1], Some(OUTSIDE)),
        (one, one, [0, -1, 0], [16, 16, 1], Some(OUTSIDE)),
        (one, one, [0, 0, 0], [17, 16, 1], Some(OUTSIDE)),
        (one, one, [0, 0, 0], [0, 16, 1], Some(OUTSIDE)),
        (one, one, [0, 0, 0], [16, 16, 2], Some(COPY_DEPTH)),
    ] {
        let region = vk::ImageCopy2::default()
            .src_subresource(from)
            .dst_subresource(to)
            .dst_offset(at(dst_offset))
            .extent(extent(size));
        let found = copy_problem(&small, &large, &region);
        assert_eq!(found, expected, "{region:?}");
    }
}

#[test]
fn slices_copy_to_as_many_layers() {
    let flat = image(RGBA8, [16, 16, 1]);
    let deep = image(RGBA8, [16, 16, 4]);
    let region = |from, to, z, depth| {
        vk::ImageCopy2::default()
            .src_subresource(layers(A::COLOR, 0, from))
            .dst_subresource(layers(A::COLOR, 0, to))
            .src_offset(at([0, 0, z]))
            .extent(extent([16, 16, depth]))
    };
    for (src, dst, region, expected) in [
        (&deep, &flat, region(1, 2, 2, 2), None),
        (&deep, &flat, region(1, 1, 3, 1), None),
        (&deep, &flat, region(1, 2, 0, 1), Some(COPY_COUNT)),
        (&deep, &flat, region(1, 2, 3, 2), Some(OUTSIDE)),
        (&flat, &deep, region(2, 1, 0, 2), None),
        (&flat, &deep, region(2, 1, 0, 3), Some(COPY_COUNT)),
        (&flat, &deep, region(2, 1, 1, 2), Some(OUTSIDE)),
        (&deep, &deep, region(1, 1, 0, 4), None),
        (&deep, &deep, region(1, 1, 1, 4), Some(OUTSIDE)),
        (&deep, &deep, region(1, 2, 0, 4), Some(LAYERS)),
    ] {
        let found = copy_problem(src, dst, &region);
        assert_eq!(found, expected, "{region:?}");
    }
    let row = vk::ImageCopy2::default()
        .src_subresource(layers(A::COLOR, 0, 2))
        .dst_subresource(layers(A::COLOR, 0, 1))
        .extent(extent([16, 1, 2]));
    assert_eq!(copy_problem(&line(16), &deep, &row), Some(COPY_DEPTH));
}

#[test]
fn blocks_copy_to_as_many_texels() {
    // Blocks of 8 bytes, 4 by 4 texels, and a level of one and a half of them.
    let blocks = image(F::BC1_RGBA_UNORM_BLOCK, [16, 16, 1]);
    let partial = image(F::BC1_RGBA_UNORM_BLOCK, [6, 6, 1]);
    let texels = image(F::R16G16B16A16_UINT, [4, 4, 1]);
    let two_texels = image(F::R16G16B16A16_UINT, [2, 2, 1]);
    let region = |size: u32, x| {
        vk::ImageCopy2::default()
            .src_subresource(layers(A::COLOR, 0, 1))
            .dst_subresource(layers(A::COLOR, 0, 1))
            .dst_offset(at([x, 0, 0]))
            .extent(extent([size, size, 1]))
    };
    for (src, dst, region, expected) in [
        (&blocks, &texels, region(16, 0), None),
        (&blocks, &texels, region(8, 2), None),
        (&blocks, &texels, region(8, 3), Some(OUTSIDE)),
        (&blocks, &texels, region(7, 0), Some(BLOCKS)),
        (&texels, &blocks, region(4, 0), None),
        (&texels, &blocks, region(2, 8), None),
        (&texels, &blocks, region(2, 2), Some(BLOCKS)),
        (&texels, &blocks, region(2, 12), Some(OUTSIDE)),
        // The last block of a level can stick out of it.
        (&partial, &texels, region(6, 0), None),
        (&two_texels, &partial, region(2, 0), None),
        (&texels, &partial, region(3, 0), Some(OUTSIDE)),
        (&partial, &blocks, region(6, 0), None),
        (&blocks, &partial, region(4, 0), None),
        (&blocks, &partial, region(8, 0), Some(OUTSIDE)),
    ] {
        let found = copy_problem(src, dst, &region);
        assert_eq!(found, expected, "{region:?} of {:?}", src.format);
    }
}

#[test]
fn planes_copy_at_their_own_size() {
    let planar = image(F::G8_B8R8_2PLANE_420_UNORM, [16, 16, 1]);
    let chroma = image(F::R8G8_UNORM, [16, 16, 1]);
    for (size, expected) in [(8, None), (9, Some(OUTSIDE))] {
        let region = vk::ImageCopy2::default()
            .src_subresource(layers(A::PLANE_1, 0, 1))
            .dst_subresource(layers(A::COLOR, 0, 1))
            .extent(extent([size, 8, 1]));
        assert_eq!(copy_problem(&planar, &chroma, &region), expected);
    }
}

fn blit(
    (from, src): (vk::ImageSubresourceLayers, [[i32; 3]; 2]),
    (to, dst): (vk::ImageSubresourceLayers, [[i32; 3]; 2]),
) -> vk::ImageBlit2<'static> {
    vk::ImageBlit2::default()
        .src_subresource(from)
        .src_offsets(src.map(at))
        .dst_subresource(to)
        .dst_offsets(dst.map(at))
}

fn blit_problem(
    src: &ImageFacts<'_>,
    dst: &ImageFacts<'_>,
    region: &vk::ImageBlit2<'_>,
) -> Option<&'static str> {
    refusal(check_blit_region((src, dst), region, false))
}

#[test]
fn blits_lie_in_both_images() {
    let flat = image(RGBA8, [16, 16, 1]);
    let one = layers(A::COLOR, 0, 1);
    let both = layers(A::COLOR, 0, 2);
    let whole = [[0, 0, 0], [16, 16, 1]];
    let empty = Some("a blit writes at least a texel");
    let count = Some("a blit reads as many layers as it writes");
    for (from, to, expected) in [
        ((one, whole), (one, [[0, 0, 0], [8, 8, 1]]), None),
        ((both, whole), (both, whole), None),
        // Corners in another order mirror the image.
        ((one, [[16, 0, 0], [0, 16, 1]]), (one, whole), None),
        (
            (one, [[0, 0, 1], [16, 16, 0]]),
            (one, whole),
            Some(BLIT_OUTSIDE),
        ),
        (
            (one, [[0, 0, 0], [17, 16, 1]]),
            (one, whole),
            Some(BLIT_OUTSIDE),
        ),
        (
            (one, whole),
            (one, [[-1, 0, 0], [8, 8, 1]]),
            Some(BLIT_OUTSIDE),
        ),
        ((one, whole), (one, [[8, 0, 0], [8, 8, 1]]), empty),
        ((both, whole), (one, whole), count),
        ((layers(A::COLOR, 1, 2), whole), (one, whole), Some(LAYERS)),
        (
            (layers(A::empty(), 0, 1), whole),
            (one, whole),
            Some(BLIT_ASPECTS),
        ),
    ] {
        let region = blit(from, to);
        assert_eq!(blit_problem(&flat, &flat, &region), expected, "{region:?}");
    }
}

#[test]
fn blits_name_aspects_that_both_images_have() {
    let deep = image(F::D24_UNORM_S8_UINT, [16, 16, 1]);
    let whole = [[0, 0, 0], [16, 16, 1]];
    for (from, to, expected) in [
        (A::DEPTH, A::DEPTH, None),
        (A::DEPTH | A::STENCIL, A::DEPTH | A::STENCIL, None),
        (A::DEPTH, A::STENCIL, Some(BLIT_ASPECTS)),
        (A::COLOR, A::COLOR, Some(BLIT_ASPECTS)),
    ] {
        let region = blit((layers(from, 0, 1), whole), (layers(to, 0, 1), whole));
        assert_eq!(blit_problem(&deep, &deep, &region), expected, "{from:?}");
    }
}

#[test]
fn blits_with_3d_images_take_first_layers() {
    let flat = image(RGBA8, [16, 16, 1]);
    let deep = image(RGBA8, [16, 16, 4]);
    let one = layers(A::COLOR, 0, 1);
    let second = layers(A::COLOR, 1, 1);
    let whole = [[0, 0, 0], [16, 16, 1]];
    let slices = [[0, 0, 4], [16, 16, 2]];
    let first = Some("a blit with a 3D image takes the first layer of both");
    for (from, to, expected) in [
        ((one, slices), (one, whole), None),
        (
            (one, [[0, 0, 0], [16, 16, 5]]),
            (one, whole),
            Some(BLIT_OUTSIDE),
        ),
        ((one, slices), (second, whole), first),
    ] {
        let region = blit(from, to);
        assert_eq!(blit_problem(&deep, &flat, &region), expected, "{region:?}");
    }
    let tall = blit((one, [[0, 0, 0], [16, 0, 1]]), (one, whole));
    assert_eq!(blit_problem(&line(16), &flat, &tall), Some(BLIT_OUTSIDE));
}

#[test]
fn resolves_lie_in_both_images() {
    let many = ImageFacts {
        samples: vk::SampleCountFlags::TYPE_4,
        ..image(RGBA8, [16, 16, 1])
    };
    let small = image(RGBA8, [8, 8, 1]);
    let one = layers(A::COLOR, 0, 1);
    let both = layers(A::COLOR, 0, 2);
    let count = Some("a resolve reads as many layers as it writes");
    let aspect = Some("a resolve names the color aspect of both images");
    for (from, to, size, expected) in [
        (one, one, [8, 8, 1], None),
        (both, both, [8, 8, 1], None),
        (both, one, [8, 8, 1], count),
        (one, one, [9, 8, 1], Some(OUTSIDE)),
        (one, one, [8, 8, 2], Some(OUTSIDE)),
        (one, one, [8, 8, 0], Some(OUTSIDE)),
        (layers(A::empty(), 0, 1), one, [8, 8, 1], aspect),
    ] {
        let region = vk::ImageResolve2::default()
            .src_subresource(from)
            .dst_subresource(to)
            .extent(extent(size));
        let found = refusal(check_resolve_region((&many, &small), &region, false));
        assert_eq!(found, expected, "{region:?}");
    }
}

#[test]
fn the_rest_of_the_layers_counts_as_what_it_is() {
    let flat = image(RGBA8, [16, 16, 1]);
    let rest = |first| layers(A::COLOR, first, vk::REMAINING_ARRAY_LAYERS);
    let one = layers(A::COLOR, 0, 1);
    for (from, all_left, expected) in [
        (rest(1), true, None),
        (rest(0), true, Some(COPY_COUNT)),
        (rest(1), false, Some(LAYERS)),
    ] {
        let region = vk::ImageCopy2::default()
            .src_subresource(from)
            .dst_subresource(one)
            .extent(extent([1, 1, 1]));
        let checked = check_copy_region((&flat, &flat), &region, all_left);
        assert_eq!(refusal(checked), expected, "{from:?}");
    }
}
