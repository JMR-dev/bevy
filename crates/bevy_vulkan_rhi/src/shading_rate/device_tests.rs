//! Device tests for fragment shading rates: the triangle scene drawn with
//! a fragment shader that writes its shading rate into red, set by the
//! pipeline, the recorder and an attachment image.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::FragmentShadingRateCombinerOpKHR as Op;

use super::{
    attachment_rate, fragment_shading_rates, shading_rate_attachment, texel_limits,
    FragmentShadingRate,
};
use crate::barrier::{Access, Contents};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::device::extension_properties;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, ATTRIBUTES, BINDINGS, SIZE, VERTEX,
};
use crate::pipeline::{GraphicsPipelineDesc, GraphicsState, Pipeline, PipelineError, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::shading_rate::ShadingRateError;
use crate::test_fixture::assert_refused;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const RATE_FRAGMENT: &[u8] = include_bytes!("../test_shaders/shading_rate.frag.spv");
/// `gl_ShadingRateEXT`'s flags for 2 × 2 and 2 × 1 pixel fragments.
const TWO_BY_TWO: u8 = 5;
const TWO_WIDE: u8 = 4;
const DYNAMIC_RATE: [vk::DynamicState; 1] = [vk::DynamicState::FRAGMENT_SHADING_RATE_KHR];

/// A device with every kind of fragment shading rate, or `None` when the
/// GPU lacks one.
fn rate_device(test_name: &'static str) -> Option<TestDevice> {
    let features = [
        "pipelineFragmentShadingRate",
        "primitiveFragmentShadingRate",
        "attachmentFragmentShadingRate",
    ];
    let extension = ash::khr::fragment_shading_rate::NAME;
    support_for(test_name, &[extension], &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceFragmentShadingRateFeaturesKHR| {
            f.pipeline_fragment_shading_rate(true)
                .primitive_fragment_shading_rate(true)
                .attachment_fragment_shading_rate(true)
        });
    test_device_with(test_name, &request)
}

/// The triangle pipeline with the rate-writing fragment shader, adjusted.
fn rate_pipeline(
    test: &TestDevice,
    scene: &TriangleScene,
    adjust: impl FnOnce(&mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    let flags = vk::PipelineCreateFlags2KHR::empty();
    rate_pipeline_with(test, scene, RATE_FRAGMENT, flags, adjust)
}

/// Like [`rate_pipeline`], with `fragment` as the fragment shader and
/// made with `flags`.
pub(super) fn rate_pipeline_with(
    test: &TestDevice,
    scene: &TriangleScene,
    fragment: &[u8],
    flags: vk::PipelineCreateFlags2KHR,
    adjust: impl FnOnce(&mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    let vertex = test_module(&test.device, "triangle.vert", VERTEX);
    let front = [ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex)];
    let with_vertices = |state: &mut GraphicsState<'_>| {
        state.vertex_input.bindings = &BINDINGS;
        state.vertex_input.attributes = &ATTRIBUTES;
        adjust(state);
    };
    scene.with_fragment_desc(test, &front, fragment, with_vertices, |desc| {
        test_pipelines::graphics(&GraphicsPipelineDesc { flags, ..*desc })
    })
}

/// The red byte at the target's center, where the triangle is.
pub(super) fn center_rate(scene: &TriangleScene) -> u8 {
    pixel(&scene.pixels(), SIZE / 2, SIZE / 2)[0]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn pipelines_and_recorders_set_the_fragment_size() {
    let Some(test) = rate_device("pipelines_and_recorders_set_the_fragment_size") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let fixed = rate_pipeline(&test, &scene, |state| {
        state.shading_rate = Some(FragmentShadingRate::new(2, 2));
    })
    .unwrap();
    scene.draw_with(&test, &fixed, |_| {});
    assert_eq!(center_rate(&scene), TWO_BY_TWO);

    let scene = TriangleScene::new(&test);
    let set = rate_pipeline(&test, &scene, |state| state.dynamic_states = &DYNAMIC_RATE).unwrap();
    scene.draw_with(&test, &set, |recorder| {
        let refused = recorder.set_fragment_shading_rate(FragmentShadingRate::new(3, 3));
        assert!(matches!(
            refused,
            Err(VulkanError::ShadingRate(ShadingRateError::Invalid(_)))
        ));
        recorder
            .set_fragment_shading_rate(FragmentShadingRate::new(2, 1))
            .unwrap();
    });
    assert_eq!(center_rate(&scene), TWO_WIDE);
    drop((fixed, set, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn lists_the_rates_the_device_offers() {
    let Some(test) = rate_device("lists_the_rates_the_device_offers") else {
        return;
    };
    let rates = fragment_shading_rates(&test.device).unwrap().unwrap();
    let offers = |width, height| {
        rates.iter().any(|rate| {
            rate.fragment_size == vk::Extent2D { width, height }
                && rate.sample_counts.contains(vk::SampleCountFlags::TYPE_1)
        })
    };
    assert!(offers(1, 1) && offers(2, 2), "{rates:?}");
    test.finish();
}

/// A shading rate image with a texel per `texel` pixels of the target,
/// and its view.
pub(super) fn rate_attachment(
    test: &TestDevice,
    texel: vk::Extent2D,
) -> (Arc<Image>, Arc<ImageView>) {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR
        | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIZE.div_ceil(texel.width),
            height: SIZE.div_ceil(texel.height),
            depth: 1,
        },
        ..ImageDesc::new("shading rates", vk::Format::R8_UINT, usage)
    };
    let image = Image::new(&allocator, &desc).unwrap();
    let view_desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let view = ImageView::new(&image, &view_desc).unwrap();
    (image, view)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn views_of_rate_images_are_flat() {
    let Some(test) = rate_device("views_of_rate_images_are_flat") else {
        return;
    };
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    let desc = ImageDesc {
        array_layers: 6,
        flags: vk::ImageCreateFlags::CUBE_COMPATIBLE,
        ..ImageDesc::new("shading rates", vk::Format::R8_UINT, usage)
    };
    let image = Image::new(&allocator, &desc).unwrap();
    let view = |view_type| ImageView::new(&image, &ImageViewDesc::whole(&image, view_type));
    let refusal = ImageError::Invalid("views of shading rate images are 2D or 2D arrays");
    assert_refused(view(vk::ImageViewType::CUBE), refusal);

    let properties: vk::PhysicalDeviceFragmentShadingRatePropertiesKHR<'_> =
        extension_properties(&test.device, ash::khr::fragment_shading_rate::NAME).unwrap();
    let layers = view(vk::ImageViewType::TYPE_2D_ARRAY);
    if properties.layered_shading_rate_attachments == vk::TRUE {
        drop(layers.unwrap());
    } else {
        let reason = "the device's shading rate attachments have one layer";
        assert_refused(layers, ImageError::Invalid(reason));
    }
    drop((image, allocator));
    test.finish();
}

/// Fills the fresh rate `image` with `value`, ready for rendering to
/// read.
///
/// # Safety
///
/// No earlier list touched the image.
pub(super) unsafe fn fill_rates(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>, value: u8) {
    let range = [full_range(image)];
    let rate = vk::ClearColorValue {
        uint32: [u32::from(value), 0, 0, 0],
    };
    let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    // SAFETY: the image is fresh, and the barriers order the clear
    // between its discard and rendering's reads.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                range[0],
                &[],
                &[Access::TransferWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder
            .clear_color_image(image, layout, rate, &range)
            .unwrap();
        recorder
            .image_barrier_on(
                image,
                range[0],
                &[Access::TransferWrite],
                &[Access::FragmentShadingRateAttachment],
                Contents::Keep,
            )
            .unwrap();
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn an_attachment_sets_the_rate_it_covers() {
    let Some(test) = rate_device("an_attachment_sets_the_rate_it_covers") else {
        return;
    };
    let limits = texel_limits(&test.device).unwrap();
    let (image, view) = rate_attachment(&test, limits.max);
    let scene = TriangleScene::new(&test);
    let flags = vk::PipelineCreateFlags2KHR::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT;
    let pipeline = rate_pipeline_with(&test, &scene, RATE_FRAGMENT, flags, |state| {
        state.shading_rate = Some(FragmentShadingRate {
            combiner_ops: [Op::KEEP, Op::REPLACE],
            ..FragmentShadingRate::default()
        });
    });
    let pipeline = pipeline.unwrap();
    let mut attachment = shading_rate_attachment(&view, limits.max).unwrap();
    let value = attachment_rate(2, 2).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "shading rate attachment").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the images are fresh, the barriers order the clear before
    // rendering reads the rates, and the views are retained.
    unsafe {
        fill_rates(&mut recorder, &image, value);
        recorder.retain(view.clone());
        scene.begin_with(&mut recorder, Some(&mut attachment));
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    assert_eq!(center_rate(&scene), TWO_BY_TWO);
    drop((pipeline, view, image, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_rates_and_attachments_the_device_cannot_use() {
    let Some(test) = rate_device("refuses_rates_and_attachments_the_device_cannot_use") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let odd = rate_pipeline(&test, &scene, |state| {
        state.shading_rate = Some(FragmentShadingRate::new(3, 1));
    });
    assert!(matches!(
        odd,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    let limits = texel_limits(&test.device).unwrap();
    let (_image, view) = rate_attachment(&test, limits.max);
    let odd_texel = vk::Extent2D {
        width: 3,
        height: 3,
    };
    assert!(shading_rate_attachment(&view, odd_texel).is_err());
    let not_rates = scene.view.clone();
    assert!(matches!(
        shading_rate_attachment(&not_rates, limits.max),
        Err(VulkanError::ShadingRate(ShadingRateError::Invalid(_)))
    ));
    drop((view, not_rates, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shading_rates_need_the_extension() {
    let Some(test) = test_device("shading_rates_need_the_extension") else {
        return;
    };
    assert!(fragment_shading_rates(&test.device).unwrap().is_none());
    assert!(texel_limits(&test.device).is_none());
    let scene = TriangleScene::new(&test);
    let coarse = scene.pipeline(&test, |state| {
        state.shading_rate = Some(FragmentShadingRate::new(2, 2));
    });
    assert!(matches!(
        coarse,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "pipelineFragmentShadingRate"
        )))
    ));
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        assert!(matches!(
            recorder.set_fragment_shading_rate(FragmentShadingRate::default()),
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        ));
    });
    drop((pipeline, scene));
    test.finish();
}
