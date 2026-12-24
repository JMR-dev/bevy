//! Device tests for the image views framebuffers take.

use alloc::sync::Arc;

use ash::vk;

use super::{
    AttachmentDesc, AttachmentReference, Framebuffer, RenderPass, RenderPassDesc, RenderPassError,
    SubpassDesc,
};
use crate::commands::{CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::pipeline::triangle_scene::submit_and_wait;
use crate::queue_selection::QueueRole;
use crate::test_fixture::{assert_refused, empty_framebuffer};
use crate::test_support::{skip, test_device, TestDevice};

const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SIZE: u32 = 16;
const COLOR: vk::ImageUsageFlags = vk::ImageUsageFlags::COLOR_ATTACHMENT;

/// A pass drawing into one color attachment of `format`, with one sample.
fn one_color(test: &TestDevice, format: vk::Format) -> Arc<RenderPass> {
    let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
    let colors = [AttachmentReference::new(0, layout)];
    let desc = RenderPassDesc {
        name: "one color",
        attachments: &[AttachmentDesc::new(format, layout)],
        subpasses: &[SubpassDesc::colors(&colors)],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap()
}

/// A square image the pass can draw into.
fn drawable() -> ImageDesc<'static> {
    ImageDesc {
        extent: vk::Extent3D {
            width: SIZE,
            height: SIZE,
            depth: 1,
        },
        ..ImageDesc::new("target", FORMAT, COLOR)
    }
}

/// A view of a new image, as `adjust` leaves its description.
fn view_of(
    allocator: &Arc<MemoryAllocator>,
    image: &ImageDesc<'_>,
    view_type: vk::ImageViewType,
    adjust: impl FnOnce(&mut ImageViewDesc<'static>),
) -> Arc<ImageView> {
    let image = Image::new(allocator, image).unwrap();
    let mut desc = ImageViewDesc::whole(&image, view_type);
    adjust(&mut desc);
    ImageView::new(&image, &desc).unwrap()
}

/// A framebuffer of `view` alone.
fn framebuffer(
    render_pass: &Arc<RenderPass>,
    view: &Arc<ImageView>,
) -> Result<Arc<Framebuffer>, VulkanError> {
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    Framebuffer::new(render_pass, "one view", &[view], extent, 1)
}

/// Views the pass can't draw into, each with the reason.
fn mismatched(allocator: &Arc<MemoryAllocator>) -> Vec<(Arc<ImageView>, &'static str)> {
    let flat = vk::ImageViewType::TYPE_2D;
    let other_format = ImageDesc {
        format: vk::Format::B8G8R8A8_UNORM,
        ..drawable()
    };
    let samples = ImageDesc {
        samples: vk::SampleCountFlags::TYPE_4,
        ..drawable()
    };
    let sampled = ImageDesc {
        usage: vk::ImageUsageFlags::SAMPLED,
        ..drawable()
    };
    let mips = ImageDesc {
        mip_levels: 2,
        ..drawable()
    };
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        ..drawable()
    };
    let swizzle = |desc: &mut ImageViewDesc<'static>| {
        desc.components.r = vk::ComponentSwizzle::G;
    };
    vec![
        (
            view_of(allocator, &other_format, flat, |_| {}),
            "an image view's format is its attachment's",
        ),
        (
            view_of(allocator, &samples, flat, |_| {}),
            "an image view has its attachment's sample count",
        ),
        (
            view_of(allocator, &sampled, flat, |_| {}),
            "an image view allows each use of its attachment",
        ),
        (
            view_of(allocator, &mips, flat, |_| {}),
            "a framebuffer's image view covers one mip level",
        ),
        (
            view_of(allocator, &drawable(), flat, swizzle),
            "a framebuffer's image view has no swizzle",
        ),
        (
            view_of(allocator, &volume, vk::ImageViewType::TYPE_3D, |_| {}),
            "a framebuffer's image view isn't 3D",
        ),
    ]
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn framebuffers_refuse_views_unlike_their_attachments() {
    let Some(test) = test_device("framebuffers_refuse_views_unlike_their_attachments") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let render_pass = one_color(&test, FORMAT);
    for (view, reason) in mismatched(&allocator) {
        let made = framebuffer(&render_pass, &view);
        assert_refused(made, RenderPassError::Invalid(reason));
    }
    let last_level = |desc: &mut ImageViewDesc<'static>| {
        desc.range.base_mip_level = 1;
        desc.range.level_count = vk::REMAINING_MIP_LEVELS;
    };
    let mips = ImageDesc {
        extent: vk::Extent3D {
            width: SIZE * 2,
            height: SIZE * 2,
            depth: 1,
        },
        mip_levels: 2,
        ..drawable()
    };
    let level = view_of(&allocator, &mips, vk::ImageViewType::TYPE_2D, last_level);
    assert_eq!(full_range(level.image()).level_count, 2);
    drop(framebuffer(&render_pass, &level).unwrap());
    drop((level, render_pass, allocator));
    test.finish();
}

/// Checks the largest framebuffer on a view of `image`'s `aspect` as
/// `format` is `SIZE` square.
fn check_largest(
    test: &TestDevice,
    image: &ImageDesc<'_>,
    (format, aspect): (vk::Format, vk::ImageAspectFlags),
) {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let render_pass = one_color(test, format);
    let view = view_of(&allocator, image, vk::ImageViewType::TYPE_2D, |desc| {
        desc.format = format;
        desc.range.aspect_mask = aspect;
    });
    let make = |width, height| {
        let extent = vk::Extent2D { width, height };
        Framebuffer::new(&render_pass, "largest", &[&view], extent, 1)
    };
    drop(make(SIZE, SIZE).unwrap());
    for (width, height) in [(SIZE + 1, SIZE), (SIZE, SIZE + 1)] {
        assert_refused(
            make(width, height),
            RenderPassError::Invalid("an image view is smaller than the framebuffer"),
        );
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn framebuffers_fit_the_texels_their_views_read() {
    let Some(test) = test_device("framebuffers_fit_the_texels_their_views_read") else {
        return;
    };
    let mutable = vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE;
    let scaled = |format, scale, flags| ImageDesc {
        format,
        flags: mutable | flags,
        extent: vk::Extent3D {
            width: SIZE * scale,
            height: SIZE * scale,
            depth: 1,
        },
        ..drawable()
    };
    let blocks = vk::ImageCreateFlags::BLOCK_TEXEL_VIEW_COMPATIBLE;
    let compressed = scaled(vk::Format::BC7_UNORM_BLOCK, 4, blocks);
    let texels = vk::Format::R32G32B32A32_UINT;
    check_largest(&test, &compressed, (texels, vk::ImageAspectFlags::COLOR));
    let none = vk::ImageCreateFlags::empty();
    let planar = scaled(vk::Format::G8_B8R8_2PLANE_420_UNORM, 2, none);
    let chroma = (vk::Format::R8G8_UNORM, vk::ImageAspectFlags::PLANE_1);
    check_largest(&test, &planar, chroma);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn render_areas_stay_inside_their_framebuffer() {
    let Some(test) = test_device("render_areas_stay_inside_their_framebuffer") else {
        return;
    };
    let framebuffer = empty_framebuffer(&test.device);
    let vk::Extent2D { width, height } = framebuffer.extent();
    let area = |x, y, width, height| vk::Rect2D {
        offset: vk::Offset2D { x, y },
        extent: vk::Extent2D { width, height },
    };
    let empty = "a render area isn't empty";
    let outside = "a render area stays inside its framebuffer";
    let refusals = [
        (area(0, 0, 0, height), empty),
        (area(0, 0, width, 0), empty),
        (area(-1, 0, width, height), outside),
        (area(0, -1, width, height), outside),
        (area(1, 0, width, height), outside),
        (area(0, 1, width, height), outside),
        (area(i32::MAX, 0, u32::MAX, height), outside),
        (area(0, 1, width, u32::MAX), outside),
    ];
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "render areas").unwrap();
    let mut recorder = pool.begin().unwrap();
    for (area, reason) in refusals {
        // SAFETY: the framebuffer has no images.
        let begun = unsafe { recorder.begin_render_pass(&framebuffer, area, &[]) };
        assert_refused(begun, RenderPassError::Invalid(reason));
    }
    // SAFETY: as above, and nothing is begun inside the pass.
    unsafe {
        let corner = area(1, 2, width - 1, height - 2);
        recorder
            .begin_render_pass(&framebuffer, corner, &[])
            .unwrap();
        recorder.end_render_pass().unwrap();
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    drop((pool, timeline, framebuffer));
    test.finish();
}

/// A pass whose only attachment is a depth one of `format`.
fn one_depth(test: &TestDevice, format: vk::Format) -> Arc<RenderPass> {
    let layout = vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
    let subpass = SubpassDesc {
        depth_stencil: Some(AttachmentReference::new(0, layout)),
        ..SubpassDesc::default()
    };
    let desc = RenderPassDesc {
        name: "one depth",
        attachments: &[AttachmentDesc::new(format, layout)],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn framebuffers_refuse_depth_slices_of_3d_images() {
    let name = "framebuffers_refuse_depth_slices_of_3d_images";
    let Some(test) = test_device(name) else {
        return;
    };
    let format = vk::Format::D16_UNORM;
    let volume = ImageDesc {
        format,
        image_type: vk::ImageType::TYPE_3D,
        flags: vk::ImageCreateFlags::TYPE_2D_ARRAY_COMPATIBLE,
        usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
        ..drawable()
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    match Image::new(&allocator, &volume) {
        Ok(image) => {
            let desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
            let slice = ImageView::new(&image, &desc).unwrap();
            assert_refused(
                framebuffer(&one_depth(&test, format), &slice),
                RenderPassError::Invalid(
                    "a framebuffer's depth or stencil isn't a slice of a 3D image",
                ),
            );
        }
        Err(VulkanError::Image(ImageError::Unsupported { .. })) => {
            skip(name, &"no 3D depth images");
        }
        Err(error) => panic!("{error}"),
    }
    drop(allocator);
    test.finish();
}
