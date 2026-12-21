//! Device tests for graphics pipelines: an indexed triangle drawn with
//! vertex buffers and read back.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    spirv_words, ColorTarget, GraphicsPipelineDesc, GraphicsState, Pipeline, PipelineError,
    ShaderModule, ShaderStage, Targets,
};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, CommandRecorder, IndexType, QueueTimeline};
use crate::descriptor::PipelineLayout;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, test_device_with, TestDevice};

const VERTEX: &[u8] = include_bytes!("../test_shaders/triangle.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("../test_shaders/triangle.frag.spv");
const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SIZE: u32 = 64;
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Position then color, per vertex.
const VERTICES: [[f32; 6]; 3] = [
    [-0.5, -0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
    [0.5, -0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
    [0.0, 0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
];
const BINDINGS: [vk::VertexInputBindingDescription; 1] = [vk::VertexInputBindingDescription {
    binding: 0,
    stride: 24,
    input_rate: vk::VertexInputRate::VERTEX,
}];
const ATTRIBUTES: [vk::VertexInputAttributeDescription; 2] = [
    vk::VertexInputAttributeDescription {
        location: 0,
        binding: 0,
        format: vk::Format::R32G32_SFLOAT,
        offset: 0,
    },
    vk::VertexInputAttributeDescription {
        location: 1,
        binding: 0,
        format: vk::Format::R32G32B32A32_SFLOAT,
        offset: 8,
    },
];

fn buffer(
    allocator: &Arc<MemoryAllocator>,
    name: &str,
    size: u64,
    usage: vk::BufferUsageFlags,
    memory: MemoryUsage,
) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

/// The triangle pipeline, with `adjust` applied to its default state.
fn triangle_pipeline(
    test: &TestDevice,
    layout: &Arc<PipelineLayout>,
    adjust: impl FnOnce(&mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    let vertex = ShaderModule::new(&test.device, "triangle.vert", &spirv_words(VERTEX).unwrap())?;
    let fragment = ShaderModule::new(
        &test.device,
        "triangle.frag",
        &spirv_words(FRAGMENT).unwrap(),
    )?;
    let stages = [
        ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex),
        ShaderStage::new(vk::ShaderStageFlags::FRAGMENT, &fragment),
    ];
    let colors = [ColorTarget::new(RGBA8)];
    let mut state = GraphicsState::new(
        &stages,
        Targets {
            colors: &colors,
            ..Targets::default()
        },
    );
    state.vertex_input.bindings = &BINDINGS;
    state.vertex_input.attributes = &ATTRIBUTES;
    state.dynamic_states = &[
        vk::DynamicState::BLEND_CONSTANTS,
        vk::DynamicState::STENCIL_REFERENCE,
    ];
    adjust(&mut state);
    Pipeline::graphics(&GraphicsPipelineDesc::new("triangle", layout, state))
}

/// Records the triangle into `view`, then copies `image` to `readback`.
///
/// # Safety
///
/// `image` is fresh, `view` covers it, and no other list uses `occlusion`.
unsafe fn record_triangle(
    recorder: &mut CommandRecorder<'_>,
    (pipeline, occlusion): (&Arc<Pipeline>, &Arc<QueryPool>),
    (image, view): (&Arc<Image>, &Arc<ImageView>),
    (vertices, indices, readback): (&Arc<Buffer>, &Arc<Buffer>, &Arc<Buffer>),
) {
    let area = vk::Rect2D::default().extent(vk::Extent2D {
        width: SIZE,
        height: SIZE,
    });
    let clear = vk::ClearValue {
        color: vk::ClearColorValue { float32: [0.0; 4] },
    };
    let attachment = [vk::RenderingAttachmentInfo::default()
        .image_view(view.raw())
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(clear)];
    let info = vk::RenderingInfo::default()
        .render_area(area)
        .layer_count(1)
        .color_attachments(&attachment);
    let viewport = vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: SIZE as f32,
        height: SIZE as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    };
    let layers = vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1);
    let region = vk::BufferImageCopy::default()
        .image_subresource(layers)
        .image_extent(vk::Extent3D {
            width: SIZE,
            height: SIZE,
            depth: 1,
        });
    // SAFETY: the barriers move the fresh image through each layout in
    // order; the view, buffers and pipeline are retained.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                full_range(image),
                &[],
                &[Access::ColorAttachmentWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder.retain(view.clone());
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::OutsideRendering(_)))
        ));
        recorder.reset_queries(occlusion, 0, 1).unwrap();
        recorder.begin_rendering(&info);
        assert!(recorder.reset_queries(occlusion, 0, 1).is_err());
        assert!(matches!(
            recorder.dispatch(1, 1, 1),
            Err(VulkanError::Command(CommandError::InsideRendering(_)))
        ));
        recorder.bind_pipeline(pipeline);
        recorder.set_viewports(0, &[viewport]).unwrap();
        recorder.set_scissors(0, &[area]).unwrap();
        recorder.set_blend_constants([0.0; 4]);
        recorder
            .set_stencil_reference(vk::StencilFaceFlags::FRONT_AND_BACK, 1)
            .unwrap();
        assert!(recorder
            .set_stencil_reference(vk::StencilFaceFlags::empty(), 1)
            .is_err());
        recorder.bind_vertex_buffers(0, &[(vertices, 0)]).unwrap();
        recorder
            .bind_index_buffer(indices, 0, None, IndexType::U16)
            .unwrap();
        recorder.begin_query(occlusion, 0, true).unwrap();
        recorder.draw_indexed(3, 1, 0, 0, 0).unwrap();
        recorder.end_query(occlusion, 0).unwrap();
        recorder.end_rendering();
        let after = [Access::TransferRead];
        recorder
            .image_barrier_on(
                image,
                full_range(image),
                &[Access::ColorAttachmentWrite],
                &after,
                Contents::Keep,
            )
            .unwrap();
        recorder
            .copy_image_to_buffer(
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                readback,
                &[region],
            )
            .unwrap();
        recorder
            .buffer_barrier(readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_an_indexed_triangle_and_reads_it_back() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.occlusion_query_precise(true));
    let Some(test) = test_device_with("draws_an_indexed_triangle_and_reads_it_back", &request)
    else {
        return;
    };
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let vertex_bytes: Vec<u8> = VERTICES
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let vertices = buffer(
        &allocator,
        "vertices",
        72,
        vk::BufferUsageFlags::VERTEX_BUFFER,
        MemoryUsage::Upload,
    );
    vertices.map().unwrap().write(0, &vertex_bytes).unwrap();
    let index_bytes: Vec<u8> = [0_u16, 1, 2].iter().flat_map(|i| i.to_ne_bytes()).collect();
    let indices = buffer(
        &allocator,
        "indices",
        6,
        vk::BufferUsageFlags::INDEX_BUFFER,
        MemoryUsage::Upload,
    );
    indices.map().unwrap().write(0, &index_bytes).unwrap();
    let pixels = u64::from(SIZE * SIZE * 4);
    let readback = buffer(
        &allocator,
        "readback",
        pixels,
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
    let extent = vk::Extent3D {
        width: SIZE,
        height: SIZE,
        depth: 1,
    };
    let image = Image::new(
        &allocator,
        &ImageDesc {
            extent,
            ..ImageDesc::new("target", RGBA8, usage)
        },
    )
    .unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    let layout = PipelineLayout::new(&test.device, "empty", &[], &[]).unwrap();
    let pipeline = triangle_pipeline(&test, &layout, |_| {}).unwrap();

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "triangle").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the image is fresh and the view covers it.
    unsafe {
        record_triangle(
            &mut recorder,
            (&pipeline, &occlusion),
            (&image, &view),
            (&vertices, &indices, &readback),
        );
    }
    let list = recorder.finish().unwrap();
    drop((pipeline, view, vertices, indices));
    // SAFETY: no semaphores; the list is synchronized above.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let mut output = vec![0_u8; pixels as usize];
    readback.map().unwrap().read(0, &mut output).unwrap();
    let pixel = |x: u32, y: u32| {
        let at = ((y * SIZE + x) * 4) as usize;
        [output[at], output[at + 1], output[at + 2], output[at + 3]]
    };
    assert_eq!(
        pixel(SIZE / 2, SIZE / 2),
        [0, 255, 0, 255],
        "inside the triangle"
    );
    assert_eq!(pixel(0, 0), [0, 0, 0, 0], "outside the triangle");
    // With one sample per pixel, a precise count is the pixels drawn.
    let covered = output
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] != 0)
        .count();
    let samples = occlusion.results(0, 1).unwrap()[0].clone().unwrap()[0];
    assert_eq!(samples, covered as u64);
    timeline.maintain(usize::MAX);
    drop((
        pool, timeline, occlusion, readback, image, layout, allocator,
    ));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_graphics_state_the_device_lacks() {
    let Some(test) = test_device("refuses_graphics_state_the_device_lacks") else {
        return;
    };
    let layout = PipelineLayout::new(&test.device, "empty", &[], &[]).unwrap();
    let lines = triangle_pipeline(&test, &layout, |state| {
        state.rasterization.polygon_mode = vk::PolygonMode::LINE;
    });
    assert!(matches!(
        lines,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "fillModeNonSolid"
        )))
    ));
    let no_vertex = triangle_pipeline(&test, &layout, |state| state.stages = &state.stages[1..]);
    assert!(matches!(
        no_vertex,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop(layout);
    test.finish();
}
