//! Device tests for render passes: two subpasses each draw the triangle
//! into their own attachment, then both are read back.

use alloc::sync::Arc;

use ash::vk;

use super::{
    AttachmentDesc, AttachmentReference, Framebuffer, RenderPass, RenderPassDesc, RenderPassError,
    SubpassDependency, SubpassDesc,
};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, CommandRecorder, QueueTimeline};
use crate::device::vulkan_1_1_properties;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, INSIDE, SIZE,
};
use crate::pipeline::{GraphicsPipelineDesc, Pipeline, PipelineError, Subpass};
use crate::queue_selection::QueueRole;
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, test_device, test_device_pair, test_device_with, TestDevice};

const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const LAYER_BYTES: u64 = (SIZE * SIZE * 4) as u64;

/// An attachment cleared, drawn, then left ready to copy from.
fn attachment() -> AttachmentDesc {
    AttachmentDesc {
        load_op: vk::AttachmentLoadOp::CLEAR,
        ..AttachmentDesc::new(FORMAT, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
    }
}

fn color(index: u32) -> AttachmentReference {
    AttachmentReference::new(index, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
}

/// Each subpass's color writes, ordered before copies after the pass.
fn to_copies(subpass: u32) -> SubpassDependency {
    SubpassDependency {
        src_subpass: subpass,
        dst_subpass: vk::SUBPASS_EXTERNAL,
        src_stages: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        src_accesses: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        dst_stages: vk::PipelineStageFlags2::COPY,
        dst_accesses: vk::AccessFlags2::TRANSFER_READ,
        ..SubpassDependency::default()
    }
}

fn two_subpasses(test: &TestDevice) -> Arc<RenderPass> {
    attachment_passes(test, false)
}

/// The same, with attachments that say whether they `may_alias`.
fn attachment_passes(test: &TestDevice, may_alias: bool) -> Arc<RenderPass> {
    let attachments = [AttachmentDesc {
        may_alias,
        ..attachment()
    }; 2];
    let (first, second) = ([color(0)], [color(1)]);
    let subpasses = [SubpassDesc::colors(&first), SubpassDesc::colors(&second)];
    let dependencies = [to_copies(0), to_copies(1)];
    let desc = RenderPassDesc {
        name: "two subpasses",
        attachments: &attachments,
        subpasses: &subpasses,
        dependencies: &dependencies,
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn passes_check_how_their_subpasses_wait() {
    let Some(test) = test_device("passes_check_how_their_subpasses_wait") else {
        return;
    };
    let general = vk::ImageLayout::GENERAL;
    let used = [AttachmentReference {
        aspects: vk::ImageAspectFlags::COLOR,
        ..AttachmentReference::new(0, general)
    }];
    let subpass = SubpassDesc {
        inputs: &used,
        ..SubpassDesc::colors(&used)
    };
    let make = |dependency| {
        let desc = RenderPassDesc {
            name: "reads its own output",
            attachments: &[AttachmentDesc::new(FORMAT, general)],
            subpasses: &[subpass],
            dependencies: &[dependency],
            correlated_view_masks: &[],
        };
        RenderPass::new(&test.device, &desc)
    };
    let own = SubpassDependency {
        src_stages: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        src_accesses: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        dst_stages: vk::PipelineStageFlags2::FRAGMENT_SHADER,
        dst_accesses: vk::AccessFlags2::INPUT_ATTACHMENT_READ,
        flags: vk::DependencyFlags::BY_REGION,
        ..SubpassDependency::default()
    };
    make(own).unwrap();
    let everywhere = SubpassDependency {
        flags: vk::DependencyFlags::empty(),
        ..own
    };
    let regions = "within a subpass, fragment shaders and attachments wait by region";
    assert_refused(make(everywhere), RenderPassError::Invalid(regions));
    let after_meshes = SubpassDependency {
        src_stages: vk::PipelineStageFlags2::MESH_SHADER_EXT,
        src_accesses: vk::AccessFlags2::NONE,
        ..own
    };
    let feature = RenderPassError::FeatureNotEnabled("meshShader");
    assert_refused(make(after_meshes), feature);
    test.finish();
}

fn target(allocator: &Arc<MemoryAllocator>) -> (Arc<Image>, Arc<ImageView>) {
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIZE,
            height: SIZE,
            depth: 1,
        },
        ..ImageDesc::new("subpass target", FORMAT, usage)
    };
    let image = Image::new(allocator, &desc).unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    (image, view)
}

fn readback(allocator: &Arc<MemoryAllocator>) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "readback",
        size: LAYER_BYTES * 2,
        usage: vk::BufferUsageFlags::TRANSFER_DST,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

/// The triangle's pipeline, made for `index` of `render_pass`.
fn subpass_pipeline(
    scene: &TriangleScene,
    test: &TestDevice,
    render_pass: &Arc<RenderPass>,
    index: u32,
) -> Result<Arc<Pipeline>, VulkanError> {
    scene.with_desc(
        test,
        |_| {},
        |desc| {
            let subpass = Some(Subpass { render_pass, index });
            test_pipelines::graphics(&GraphicsPipelineDesc { subpass, ..*desc })
        },
    )
}

/// Draws the triangle with each pipeline in its subpass, then copies both
/// targets into `readback`.
///
/// # Safety
///
/// The framebuffer's images are fresh.
unsafe fn record_passes(
    recorder: &mut CommandRecorder<'_>,
    (scene, framebuffer, pipelines): (&TriangleScene, &Arc<Framebuffer>, &[Arc<Pipeline>; 2]),
    (images, readback): (&[Arc<Image>; 2], &Arc<Buffer>),
) {
    let clear = vk::ClearValue {
        color: vk::ClearColorValue { float32: [0.0; 4] },
    };
    // SAFETY: the images are fresh, the pass's dependencies order its
    // writes before the copies, and the barrier orders those before the
    // host reads.
    unsafe {
        assert!(recorder
            .begin_render_pass(framebuffer, area(), &[clear])
            .is_err());
        recorder
            .begin_render_pass(framebuffer, area(), &[clear, clear])
            .unwrap();
        for (subpass, pipeline) in pipelines.iter().enumerate() {
            if subpass > 0 {
                recorder.next_subpass().unwrap();
            } else {
                assert!(recorder.end_render_pass().is_err());
            }
            recorder.bind_pipeline(pipeline).unwrap();
            recorder.set_viewports(0, &[viewport()]).unwrap();
            recorder.set_scissors(0, &[area()]).unwrap();
            recorder
                .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
                .unwrap();
            recorder.draw(3, 1, 0, 0).unwrap();
        }
        assert!(recorder.next_subpass().is_err());
        recorder.end_render_pass().unwrap();
        for (layer, image) in images.iter().enumerate() {
            let region = vk::BufferImageCopy::default()
                .buffer_offset(LAYER_BYTES * layer as u64)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width: SIZE,
                    height: SIZE,
                    depth: 1,
                });
            recorder
                .copy_image_to_buffer(
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    readback,
                    &[region],
                )
                .unwrap();
        }
        recorder
            .buffer_barrier(readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
}

/// Mip level 1, `SIZE` across, and the last two layers of a new image.
fn smaller_level(allocator: &Arc<MemoryAllocator>) -> Arc<ImageView> {
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIZE * 2,
            height: SIZE * 2,
            depth: 1,
        },
        mip_levels: 2,
        array_layers: 3,
        ..ImageDesc::new("mips", FORMAT, vk::ImageUsageFlags::COLOR_ATTACHMENT)
    };
    let image = Image::new(allocator, &desc).unwrap();
    let range = full_range(&image)
        .base_mip_level(1)
        .level_count(1)
        .base_array_layer(1)
        .layer_count(vk::REMAINING_ARRAY_LAYERS);
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D_ARRAY);
    ImageView::new(&image, &ImageViewDesc { range, ..whole }).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn framebuffers_refuse_views_smaller_than_themselves() {
    let Some(test) = test_device("framebuffers_refuse_views_smaller_than_themselves") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let render_pass = two_subpasses(&test);
    let views = [smaller_level(&allocator), smaller_level(&allocator)];
    let make = |width, height, layers| {
        let extent = vk::Extent2D { width, height };
        Framebuffer::new(
            &render_pass,
            "sized",
            &[&views[0], &views[1]],
            extent,
            layers,
        )
    };
    let refusal = |made: Result<Arc<Framebuffer>, VulkanError>| match made {
        Err(VulkanError::RenderPass(error)) => error,
        other => panic!("expected a refusal, got {other:?}"),
    };
    let too_small = RenderPassError::Invalid("an image view is smaller than the framebuffer");
    assert_eq!(refusal(make(SIZE + 1, SIZE, 1)), too_small);
    assert_eq!(refusal(make(SIZE, SIZE + 1, 1)), too_small);
    let too_few = RenderPassError::Invalid("an image view has too few layers");
    assert_eq!(refusal(make(SIZE, SIZE, 3)), too_few);
    drop(make(SIZE, SIZE, 2).unwrap());
    drop((views, render_pass, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn framebuffers_refuse_one_view_for_two_attachments() {
    let Some(test) = test_device("framebuffers_refuse_one_view_for_two_attachments") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let (image, view) = target(&allocator);
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    let make = |render_pass| Framebuffer::new(render_pass, "aliased", &[&view, &view], extent, 1);
    let aliased = attachment_passes(&test, true);
    let unmarked = attachment_passes(&test, false);
    let reason = "attachments whose views share texels are all marked may_alias";
    assert_refused(make(&unmarked), RenderPassError::Invalid(reason));
    drop(make(&aliased).unwrap());
    drop((aliased, unmarked, view, image, allocator));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn each_subpass_draws_into_its_own_attachment() {
    let name = "each_subpass_draws_into_its_own_attachment";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let render_pass = two_subpasses(&test);
    assert!(matches!(
        subpass_pipeline(&scene, &test, &render_pass, 2),
        Err(VulkanError::RenderPass(RenderPassError::Invalid(_)))
    ));
    let foreign = two_subpasses(&other);
    assert!(matches!(
        subpass_pipeline(&scene, &test, &foreign, 0),
        Err(VulkanError::Pipeline(PipelineError::Invalid(
            "the render pass is from another device"
        )))
    ));
    drop(foreign);
    other.finish();
    let pipelines =
        [0, 1].map(|index| subpass_pipeline(&scene, &test, &render_pass, index).unwrap());
    let ((first, first_view), (second, second_view)) = (target(&allocator), target(&allocator));
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    let framebuffer = Framebuffer::new(
        &render_pass,
        "two targets",
        &[&first_view, &second_view],
        extent,
        1,
    )
    .unwrap();
    let readback = readback(&allocator);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "render pass").unwrap();
    let mut recorder = pool.begin().unwrap();
    let images = [first, second];
    // SAFETY: the targets are fresh.
    unsafe {
        record_passes(
            &mut recorder,
            (&scene, &framebuffer, &pipelines),
            (&images, &readback),
        );
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    let mut pixels = vec![0_u8; (LAYER_BYTES * 2) as usize];
    readback.map().unwrap().read(0, &mut pixels).unwrap();
    for (subpass, layer) in pixels.chunks(LAYER_BYTES as usize).enumerate() {
        assert_eq!(
            pixel(layer, SIZE / 2, SIZE / 2),
            INSIDE,
            "subpass {subpass}"
        );
        assert_eq!(pixel(layer, 0, 0), [0; 4], "subpass {subpass}");
    }
    drop((pool, timeline, framebuffer, pipelines, render_pass, images));
    drop((first_view, second_view, readback, allocator, scene));
    test.finish();
}

/// Makes a render pass of one subpass without attachments that renders the
/// views `view_mask` names.
fn viewed_pass(test: &TestDevice, view_mask: u32) -> Result<Arc<RenderPass>, VulkanError> {
    let subpass = SubpassDesc {
        view_mask,
        ..SubpassDesc::default()
    };
    let desc = RenderPassDesc {
        name: "views",
        attachments: &[],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    RenderPass::new(&test.device, &desc)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn multiview_can_come_from_its_own_struct() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceMultiviewFeatures| f.multiview(true));
    let Some(test) = test_device_with("multiview_can_come_from_its_own_struct", &request) else {
        return;
    };
    viewed_pass(&test, 0b11).unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_subpass_renders_no_more_views_than_the_device_can() {
    let name = "a_subpass_renders_no_more_views_than_the_device_can";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let max = vulkan_1_1_properties(&test.device).max_multiview_view_count;
    if max >= u32::BITS {
        skip(name, &"the device renders every view a mask can name");
        return test.finish();
    }
    viewed_pass(&test, 1 << (max - 1)).unwrap();
    let refused = viewed_pass(&test, 1 << max);
    let over = RenderPassError::Limit {
        what: "maxMultiviewViewCount",
        value: max + 1,
        max,
    };
    assert!(
        matches!(&refused, Err(VulkanError::RenderPass(error)) if *error == over),
        "{refused:?}"
    );
    test.finish();
}
