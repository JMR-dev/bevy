//! Device tests that the commands of optional features refuse objects made
//! on another device. `other_device_tests.rs` covers the core commands.

use ash::vk;

use super::{CommandError, CommandPool, IndirectDraws};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::Level;
use crate::device_request::DeviceRequest;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::MemoryUsage;
use crate::pipeline::compute_tests::{scale_layout, COMPUTE, SCALE};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{area, viewport, TriangleScene};
use crate::pipeline::{ComputePipelineDesc, PipelineError, ShaderStage};
use crate::query::{QueryKind, QueryPool};
use crate::ray_tracing::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, stages, table,
};
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{test_device_offering, test_device_with};

const BUFFER: CommandError = CommandError::Invalid("the buffer is from another device");
const IMAGE: CommandError = CommandError::Invalid("the image is from another device");
const POOL: CommandError = CommandError::Invalid("the query pool is from another device");
/// The bytes of a `VkCopyMemoryToImageIndirectCommandNV`.
const COPY_TO_IMAGE: u32 = 56;

/// A request for counted draws, conditional rendering and transform
/// feedback.
fn draw_request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::ext::conditional_rendering::NAME,
        ash::ext::transform_feedback::NAME,
    ]);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.draw_indirect_count(true));
    features.enable(|f: vk::PhysicalDeviceConditionalRenderingFeaturesEXT| {
        f.conditional_rendering(true)
    });
    features.enable(|f: vk::PhysicalDeviceTransformFeedbackFeaturesEXT| f.transform_feedback(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_and_transform_feedback_refuse_another_devices_objects() {
    let name = "draws_and_transform_feedback_refuse_another_devices_objects";
    let request = draw_request();
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let (own, foreign) = (Fixture::new(&test), Fixture::on(&another));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER
        | vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT
        | vk::BufferUsageFlags::TRANSFORM_FEEDBACK_COUNTER_BUFFER_EXT;
    let [ours, theirs] =
        [&own, &foreign].map(|fixture| fixture.buffer(&[0; 64], usage, MemoryUsage::Upload));
    let kind = QueryKind::TransformFeedbackStream;
    let their_queries = QueryPool::new(&another, "stream", kind, 1).unwrap();
    let their_counter = [Some((&theirs, 0))];
    let draws = IndirectDraws::one(0);
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the scene's target is fresh, the list is never submitted,
    // and refusals record nothing.
    unsafe {
        let begun = recorder.begin_stream_query(&their_queries, 0, 0);
        assert_refused(begun, POOL);
        let begun = recorder.begin_conditional_rendering(&theirs, 0, false);
        assert_refused(begun, BUFFER);
        scene.begin(&mut recorder);
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        let vertices = [(&scene.vertices, 0)];
        recorder.bind_vertex_buffers(0, &vertices).unwrap();
        assert_refused(recorder.draw_indirect(&theirs, draws), BUFFER);
        let counted = recorder.draw_indirect_count(&theirs, draws, &ours, 0);
        assert_refused(counted, BUFFER);
        let counted = recorder.draw_indirect_count(&ours, draws, &theirs, 0);
        assert_refused(counted, BUFFER);
        let begun = recorder.begin_transform_feedback(0, &their_counter);
        assert_refused(begun, BUFFER);
        let drawn = recorder.draw_indirect_byte_count((1, 0), (&theirs, 0), 0, 4);
        assert_refused(drawn, BUFFER);
        recorder.end_rendering();
    }
    drop(recorder.finish().unwrap());
    drop((pool, pipeline, scene, ours, own));
    drop((their_queries, theirs, foreign, another));
    test.finish();
}

/// The table is the test's own device's and the arguments the other's, so
/// each device's list refuses one of them.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn ray_traces_refuse_another_devices_table_and_arguments() {
    let name = "ray_traces_refuse_another_devices_table_and_arguments";
    let request = ray_tracing_request();
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = Scene::new(&test);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let set = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let pipeline = test_pipelines::ray_tracing(&desc(&set.layout, &stages(&modules))).unwrap();
    let table = table(&scene, &pipeline);
    let another = test.another_device_with(&request);
    let other = Fixture::on(&another);
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let arguments = other.buffer(&[0; 128], usage, MemoryUsage::Upload);
    let mut other_pool = CommandPool::new(&other.timeline, "refusals").unwrap();
    let mut other_recorder = other_pool.begin().unwrap();
    let mut pool = CommandPool::new(&scene.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the lists are never submitted, and refusals record nothing.
    unsafe {
        let traced = other_recorder.trace_rays(&table, [1; 3]);
        assert_refused(traced, BUFFER);
        let traced = other_recorder.trace_rays_indirect(&table, (&arguments, 0));
        assert_refused(traced, BUFFER);
        let traced = other_recorder.trace_rays_indirect2(&table, (&arguments, 0));
        assert_refused(traced, BUFFER);
        let traced = recorder.trace_rays_indirect(&table, (&arguments, 0));
        assert_refused(traced, BUFFER);
    }
    drop((other_recorder.finish().unwrap(), recorder.finish().unwrap()));
    drop((other_pool, arguments, other, another));
    drop((pool, table, pipeline, modules, set, top, scene));
    test.finish();
}

/// A request for NVIDIA's indirect copies, shading rate images and
/// pipeline metadata.
fn nvidia_request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::nv::copy_memory_indirect::NAME,
        ash::nv::shading_rate_image::NAME,
        ash::nv::device_generated_commands::NAME,
        ash::nv::device_generated_commands_compute::NAME,
    ]);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    features.enable(|f: vk::PhysicalDeviceCopyMemoryIndirectFeaturesNV| f.indirect_copy(true));
    features.enable(|f: vk::PhysicalDeviceShadingRateImageFeaturesNV| f.shading_rate_image(true));
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(
        |f: vk::PhysicalDeviceDeviceGeneratedCommandsComputeFeaturesNV| {
            f.device_generated_compute(true)
                .device_generated_compute_pipelines(true)
        },
    );
    request
}

/// As above, the refused objects are the test's own device's.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn nvidias_copies_rates_and_metadata_refuse_another_devices_objects() {
    let name = "nvidias_copies_rates_and_metadata_refuse_another_devices_objects";
    let request = nvidia_request();
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let (foreign, own) = (Fixture::new(&test), Fixture::on(&another));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let [ours, theirs] =
        [&own, &foreign].map(|fixture| fixture.buffer(&[0; 64], usage, MemoryUsage::Upload));
    let usage = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR
        | vk::ImageUsageFlags::TRANSFER_DST;
    let rates = ImageDesc::new("rates", vk::Format::R8_UINT, usage);
    let their_image = Image::new(&foreign.allocator, &rates).unwrap();
    let whole = ImageViewDesc::whole(&their_image, vk::ImageViewType::TYPE_2D);
    let their_view = ImageView::new(&their_image, &whole).unwrap();
    let (_layouts, their_layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let stage = ShaderStage::new(COMPUTE, &module);
    let scale = ComputePipelineDesc::new("scale", &their_layout, stage);
    let their_pipeline = test_pipelines::compute(&scale).unwrap();
    let targets = [vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)];
    let general = vk::ImageLayout::GENERAL;
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let copied = recorder.copy_memory_indirect(&theirs, 0, 1, 24);
        assert_refused(copied, BUFFER);
        let copied = recorder.copy_memory_to_image_indirect(
            &ours,
            0,
            COPY_TO_IMAGE,
            &their_image,
            general,
            &targets,
        );
        assert_refused(copied, IMAGE);
        let bound = recorder.bind_shading_rate_image(Some(&their_view));
        assert_refused(bound, IMAGE);
        let updated = recorder.update_pipeline_indirect_buffer(&their_pipeline);
        let refusal = PipelineError::Invalid("the pipeline is from another device");
        assert_refused(updated, refusal);
    }
    drop(recorder.finish().unwrap());
    drop((pool, ours, own, another));
    drop((their_pipeline, module, their_layout, _layouts));
    drop((their_view, their_image, theirs, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn buffer_markers_refuse_another_devices_buffer() {
    let request = DeviceRequest {
        extensions: vec![ash::amd::buffer_marker::NAME],
        ..DeviceRequest::default()
    };
    let name = "buffer_markers_refuse_another_devices_buffer";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let (own, foreign) = (Fixture::new(&test), Fixture::on(&another));
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let theirs = foreign.buffer(&[0; 16], usage, MemoryUsage::Upload);
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let stage = vk::PipelineStageFlags::TOP_OF_PIPE;
    // SAFETY: the list is never submitted, and the refusal records nothing.
    let marked = unsafe { recorder.write_buffer_marker(stage, (&theirs, 0), 1) };
    assert_refused(marked, BUFFER);
    drop(recorder.finish().unwrap());
    drop((pool, own, theirs, foreign, another));
    test.finish();
}
