//! Device tests for the image transfers that don't fit their images.

use alloc::sync::Arc;

use ash::vk;

use super::transfer_tests::{transfer_buffer, transfer_image};
use super::CommandPool;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageError};
use crate::sampler::SamplerError;
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;
const ONE: vk::SampleCountFlags = vk::SampleCountFlags::TYPE_1;

fn image_of(fixture: &Fixture, format: vk::Format) -> Arc<Image> {
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    Image::new(
        &fixture.allocator,
        &ImageDesc::new("transfers", format, usage),
    )
    .unwrap()
}

fn color() -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)
}

fn assert_refused(result: Result<(), VulkanError>, reason: &str) {
    assert!(
        matches!(result, Err(VulkanError::Image(ImageError::Invalid(why))) if why == reason),
        "{result:?} instead of {reason}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn clears_refuse_ranges_outside_the_image() {
    let Some(test) = test_device("clears_refuse_ranges_outside_the_image") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, ONE);
    let depth = image_of(&fixture, vk::Format::D16_UNORM);
    let mut pool = CommandPool::new(&fixture.timeline, "clears").unwrap();
    let mut recorder = pool.begin().unwrap();
    let missing = |image: &Image| vk::ImageSubresourceRange {
        base_mip_level: 9,
        base_array_layer: 700,
        ..full_range(image)
    };
    let value = vk::ClearColorValue::default();
    let deep = vk::ClearDepthStencilValue::default();
    let outside = "the range's levels and layers aren't all in the image";
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let ranges = [full_range(&image), missing(&image)];
        let cleared = recorder.clear_color_image(&image, LAYOUT, value, &ranges);
        assert_refused(cleared, outside);
        let ranges = [missing(&depth)];
        let cleared = recorder.clear_depth_stencil_image(&depth, LAYOUT, deep, &ranges);
        assert_refused(cleared, outside);
        let ranges = [full_range(&depth)];
        let cleared = recorder.clear_color_image(&depth, LAYOUT, value, &ranges);
        assert_refused(cleared, "color clears take uncompressed color images");
        let ranges = [full_range(&image)];
        let cleared = recorder.clear_depth_stencil_image(&image, LAYOUT, deep, &ranges);
        assert_refused(cleared, "depth and stencil clears take images with either");
    }
    drop(recorder.finish().unwrap());
    drop((image, depth, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn transfers_refuse_formats_that_do_not_fit() {
    let Some(test) = test_device("transfers_refuse_formats_that_do_not_fit") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let small = transfer_image(&fixture, ONE);
    let many = transfer_image(&fixture, vk::SampleCountFlags::TYPE_4);
    let large = image_of(&fixture, vk::Format::R32G32B32A32_SFLOAT);
    let integers = image_of(&fixture, vk::Format::R8G8B8A8_UINT);
    let mut pool = CommandPool::new(&fixture.timeline, "formats").unwrap();
    let mut recorder = pool.begin().unwrap();
    let extent = small.extent();
    let end = vk::Offset3D { x: 64, y: 64, z: 1 };
    let copies = [vk::ImageCopy2::default()
        .src_subresource(color())
        .dst_subresource(color())
        .extent(extent)];
    let blits = [vk::ImageBlit2::default()
        .src_subresource(color())
        .src_offsets([vk::Offset3D::default(), end])
        .dst_subresource(color())
        .dst_offsets([vk::Offset3D::default(), end])];
    let resolves = [vk::ImageResolve2::default()
        .src_subresource(color())
        .dst_subresource(color())
        .extent(extent)];
    let nearest = vk::Filter::NEAREST;
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let copied = recorder.copy_image(&small, LAYOUT, &large, LAYOUT, &copies);
        assert_refused(copied, "copies need texels or blocks of one size");
        let blitted = recorder.blit_image(&small, LAYOUT, &integers, LAYOUT, &blits, nearest);
        assert_refused(blitted, "blits don't convert to or from integers");
        let resolved = recorder.resolve_image(&many, LAYOUT, &integers, LAYOUT, &resolves);
        assert_refused(resolved, "resolves need images of one format");
    }
    drop(recorder.finish().unwrap());
    drop((small, many, large, integers, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn buffer_copies_refuse_regions_outside_either_side() {
    let Some(test) = test_device("buffer_copies_refuse_regions_outside_either_side") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, ONE);
    let buffer = transfer_buffer(&fixture);
    let region = |width, offset| {
        [vk::BufferImageCopy::default()
            .buffer_offset(offset)
            .image_subresource(color())
            .image_extent(vk::Extent3D {
                width,
                height: 1,
                depth: 1,
            })]
    };
    let mut pool = CommandPool::new(&fixture.timeline, "outside").unwrap();
    let mut recorder = pool.begin().unwrap();
    let wide = region(image.extent().width + 1, 0);
    let past = region(1, buffer.size());
    let outside = "the region is empty or runs outside its mip level";
    let past_end = "the region runs past the end of the buffer";
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        for (region, reason) in [(&wide, outside), (&past, past_end)] {
            let copied = recorder.copy_buffer_to_image(&buffer, &image, LAYOUT, region);
            assert_refused(copied, reason);
            let copied = recorder.copy_image_to_buffer(&image, LAYOUT, &buffer, region);
            assert_refused(copied, reason);
        }
    }
    drop(recorder.finish().unwrap());
    drop((image, buffer, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn image_transfers_refuse_regions_outside_either_image() {
    let Some(test) = test_device("image_transfers_refuse_regions_outside_either_image") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, ONE);
    let many = transfer_image(&fixture, vk::SampleCountFlags::TYPE_4);
    let mut pool = CommandPool::new(&fixture.timeline, "outside").unwrap();
    let mut recorder = pool.begin().unwrap();
    let size = image.extent();
    let end = vk::Offset3D {
        x: size.width.cast_signed(),
        y: size.height.cast_signed(),
        z: 1,
    };
    let past = vk::Offset3D { x: 1, y: 0, z: 0 };
    let copies = [vk::ImageCopy2::default()
        .src_subresource(color())
        .dst_subresource(color())
        .dst_offset(past)
        .extent(size)];
    let blits = [vk::ImageBlit2::default()
        .src_subresource(color())
        .src_offsets([vk::Offset3D::default(), end])
        .dst_subresource(color())
        .dst_offsets([
            past,
            vk::Offset3D {
                x: end.x + 1,
                ..end
            },
        ])];
    let resolves = [vk::ImageResolve2::default()
        .src_subresource(color())
        .src_offset(past)
        .dst_subresource(color())
        .extent(size)];
    let outside = "the region is empty or runs outside its mip level";
    let nearest = vk::Filter::NEAREST;
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let copied = recorder.copy_image(&image, LAYOUT, &image, LAYOUT, &copies);
        assert_refused(copied, outside);
        let blitted = recorder.blit_image(&image, LAYOUT, &image, LAYOUT, &blits, nearest);
        assert_refused(blitted, "a blitted region runs outside its mip level");
        let resolved = recorder.resolve_image(&many, LAYOUT, &image, LAYOUT, &resolves);
        assert_refused(resolved, outside);
    }
    drop(recorder.finish().unwrap());
    drop((image, many, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn cubic_blits_need_their_extension() {
    let Some(test) = test_device("cubic_blits_need_their_extension") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let image = transfer_image(&fixture, ONE);
    let mut pool = CommandPool::new(&fixture.timeline, "cubic").unwrap();
    let mut recorder = pool.begin().unwrap();
    let cubic = vk::Filter::CUBIC_EXT;
    // SAFETY: the list is never submitted, and refusals record nothing.
    let blitted = unsafe { recorder.blit_image(&image, LAYOUT, &image, LAYOUT, &[], cubic) };
    let refusal = "cubic filters need VK_EXT_filter_cubic or VK_IMG_filter_cubic";
    assert!(
        matches!(
            blitted,
            Err(VulkanError::Sampler(SamplerError::Invalid(why))) if why == refusal
        ),
        "{blitted:?}"
    );
    drop(recorder.finish().unwrap());
    drop((image, pool, fixture));
    test.finish();
}
