//! Device tests for dynamic state: pipelines that leave state to
//! recording, the setters, and the draw-time check that every state the
//! bound pipeline needs is set.

use ash::vk;
use ash::vk::DynamicState as S;

use super::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, ATTRIBUTES, BINDINGS, INSIDE, SIZE,
};
use super::{PipelineError, VertexInput};
use crate::commands::{CommandError, CommandPool, QueueTimeline, StencilOps};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_support::{offers, skip, test_device, test_device_with, TestDevice};

/// Every state up to Vulkan 1.3 that needs no extra feature, with
/// counted viewports and scissors.
const CORE_STATES: [S; 22] = [
    S::LINE_WIDTH,
    S::DEPTH_BIAS,
    S::BLEND_CONSTANTS,
    S::DEPTH_BOUNDS,
    S::STENCIL_COMPARE_MASK,
    S::STENCIL_WRITE_MASK,
    S::STENCIL_REFERENCE,
    S::CULL_MODE,
    S::FRONT_FACE,
    S::PRIMITIVE_TOPOLOGY,
    S::VIEWPORT_WITH_COUNT,
    S::SCISSOR_WITH_COUNT,
    S::VERTEX_INPUT_BINDING_STRIDE,
    S::DEPTH_TEST_ENABLE,
    S::DEPTH_WRITE_ENABLE,
    S::DEPTH_COMPARE_OP,
    S::DEPTH_BOUNDS_TEST_ENABLE,
    S::STENCIL_TEST_ENABLE,
    S::STENCIL_OP,
    S::RASTERIZER_DISCARD_ENABLE,
    S::DEPTH_BIAS_ENABLE,
    S::PRIMITIVE_RESTART_ENABLE,
];

fn unset(result: Result<(), VulkanError>) -> Option<S> {
    match result {
        Err(VulkanError::Command(CommandError::DynamicStateUnset(state))) => Some(state),
        _ => None,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_state_set_while_recording() {
    let Some(test) = test_device("draws_with_state_set_while_recording") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| state.dynamic_states = &CORE_STATES)
        .unwrap();
    assert_eq!(pipeline.dynamic_states(), CORE_STATES);
    let occlusion = QueryPool::new(&test.device, "culled", QueryKind::Occlusion, 2).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "dynamic").unwrap();
    let mut recorder = pool.begin().unwrap();
    let ops = StencilOps {
        fail: vk::StencilOp::KEEP,
        pass: vk::StencilOp::KEEP,
        depth_fail: vk::StencilOp::KEEP,
        compare: vk::CompareOp::ALWAYS,
    };
    let both = vk::StencilFaceFlags::FRONT_AND_BACK;
    // SAFETY: the target is fresh; every state the pipeline reads is set
    // before the draws that count, and the buffers are retained.
    unsafe {
        recorder.reset_queries(&occlusion, 0, 2).unwrap();
        scene.begin(&mut recorder);
        recorder.bind_pipeline(&pipeline).unwrap();
        assert_eq!(unset(recorder.draw(3, 1, 0, 0)), Some(S::LINE_WIDTH));
        recorder.set_line_width(1.0).unwrap();
        recorder.set_depth_bias(0.0, 0.0, 0.0).unwrap();
        recorder.set_blend_constants([0.0; 4]).unwrap();
        recorder.set_depth_bounds(0.0, 1.0).unwrap();
        recorder.set_stencil_compare_mask(both, 0xff).unwrap();
        recorder.set_stencil_write_mask(both, 0xff).unwrap();
        recorder.set_stencil_reference(both, 0).unwrap();
        recorder
            .set_front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .unwrap();
        recorder
            .set_primitive_topology(vk::PrimitiveTopology::TRIANGLE_LIST)
            .unwrap();
        recorder.set_viewports_with_count(&[viewport()]).unwrap();
        recorder.set_scissors_with_count(&[area()]).unwrap();
        recorder.set_depth_test_enable(false).unwrap();
        recorder.set_depth_write_enable(false).unwrap();
        recorder
            .set_depth_compare_op(vk::CompareOp::ALWAYS)
            .unwrap();
        recorder.set_depth_bounds_test_enable(false).unwrap();
        recorder.set_stencil_test_enable(false).unwrap();
        recorder.set_stencil_op(both, ops).unwrap();
        recorder.set_rasterizer_discard_enable(false).unwrap();
        recorder.set_depth_bias_enable(false).unwrap();
        recorder.set_primitive_restart_enable(false).unwrap();
        recorder
            .set_cull_mode(vk::CullModeFlags::FRONT_AND_BACK)
            .unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        assert_eq!(
            unset(recorder.draw(3, 1, 0, 0)),
            Some(S::VERTEX_INPUT_BINDING_STRIDE)
        );
        recorder
            .bind_vertex_buffers_with_strides(0, &[(&scene.vertices, 0, 24)])
            .unwrap();
        recorder.begin_query(&occlusion, 0, false).unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        recorder.end_query(&occlusion, 0).unwrap();
        recorder.set_cull_mode(vk::CullModeFlags::NONE).unwrap();
        recorder.begin_query(&occlusion, 1, false).unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        recorder.end_query(&occlusion, 1).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    // SAFETY: the finished submission reset both queries first.
    let samples: Vec<u64> = unsafe { occlusion.results(0, 2) }
        .unwrap()
        .into_iter()
        .map(|values| values.unwrap()[0])
        .collect();
    assert_eq!(samples[0], 0, "culling both faces draws nothing");
    assert!(samples[1] > 0, "culling neither face draws the triangle");
    let output = scene.pixels();
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), INSIDE);
    drop((pipeline, pool, timeline, occlusion, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_state_the_pipeline_or_device_lacks() {
    let Some(test) = test_device("refuses_state_the_pipeline_or_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let lone_count = scene.pipeline(&test, |state| {
        state.dynamic_states = &[S::VIEWPORT_WITH_COUNT];
    });
    assert!(matches!(
        lone_count,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    let logic_op = scene.pipeline(&test, |state| state.dynamic_states = &[S::LOGIC_OP_EXT]);
    assert!(matches!(
        logic_op,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(_)))
    ));
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let twin = scene.pipeline(&test, |_| {}).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh; the one draw that records has every
    // state its pipeline reads.
    unsafe {
        scene.begin(&mut recorder);
        assert!(recorder.set_line_width(2.0).is_err(), "needs wideLines");
        assert!(recorder.set_depth_bounds(-1.0, 1.0).is_err());
        assert!(recorder.set_depth_bounds(0.75, 0.25).is_err());
        assert!(recorder.set_depth_bounds(f32::NAN, 1.0).is_err());
        assert!(recorder
            .set_stencil_compare_mask(vk::StencilFaceFlags::empty(), 0)
            .is_err());
        assert!(recorder.set_depth_bounds_test_enable(true).is_err());
        assert!(recorder.set_patch_control_points(3).is_err());
        assert!(recorder.set_color_write_enable(&[true]).is_err());
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.set_line_width(1.0).unwrap();
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::DynamicStateStatic(
                S::LINE_WIDTH
            )))
        ));
        // Binding a pipeline drops the state it keeps static, and keeps the
        // viewport and scissor, which stay dynamic.
        recorder.bind_pipeline(&twin).unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    drop((pipeline, twin, pool, timeline, scene));
    test.finish();
}

/// A device with the logic op, patch control point, vertex input and
/// color write state on, or `None` with a skip line if it lacks one.
fn extension_device(test_name: &'static str) -> Option<TestDevice> {
    let extensions = [
        ash::ext::extended_dynamic_state2::NAME,
        ash::ext::vertex_input_dynamic_state::NAME,
        ash::ext::color_write_enable::NAME,
    ];
    let mut request = DeviceRequest::default();
    for extension in extensions {
        if !offers(test_name, extension)? {
            skip(
                test_name,
                &format_args!("no {}", extension.to_string_lossy()),
            );
            return None;
        }
        request.extensions.push(extension);
    }
    request.features.enable_core(|f| f.logic_op(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceExtendedDynamicState2FeaturesEXT| {
            f.extended_dynamic_state2_logic_op(true)
                .extended_dynamic_state2_patch_control_points(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceVertexInputDynamicStateFeaturesEXT| {
            f.vertex_input_dynamic_state(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceColorWriteEnableFeaturesEXT| f.color_write_enable(true));
    test_device_with(test_name, &request)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_extension_state() {
    let Some(test) = extension_device("draws_with_extension_state") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| {
            state.targets.logic_op = Some(vk::LogicOp::NO_OP);
            state.dynamic_states = &[
                S::LOGIC_OP_EXT,
                S::VERTEX_INPUT_EXT,
                S::COLOR_WRITE_ENABLE_EXT,
            ];
        })
        .unwrap();
    let input = VertexInput {
        bindings: &BINDINGS,
        attributes: &ATTRIBUTES,
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "extension state").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh; every state the pipeline reads is set
    // before the draw.
    unsafe {
        scene.begin(&mut recorder);
        assert!(recorder.set_patch_control_points(0).is_err());
        assert!(recorder.set_color_write_enable(&[]).is_err());
        recorder.set_patch_control_points(3).unwrap();
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder.set_logic_op(vk::LogicOp::COPY).unwrap();
        recorder.set_color_write_enable(&[true]).unwrap();
        assert_eq!(unset(recorder.draw(3, 1, 0, 0)), Some(S::VERTEX_INPUT_EXT));
        recorder.set_vertex_input(&input).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    let output = scene.pixels();
    // The pipeline's static logic op keeps nothing; the dynamic one copies.
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), INSIDE);
    drop((pipeline, pool, timeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dynamic_vertex_input_refuses_formats_vertex_buffers_cant_hold() {
    let Some(test) =
        extension_device("dynamic_vertex_input_refuses_formats_vertex_buffers_cant_hold")
    else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "vertex formats").unwrap();
    let mut recorder = pool.begin().unwrap();
    let compressed = [vk::VertexInputAttributeDescription {
        format: vk::Format::BC1_RGB_UNORM_BLOCK,
        ..ATTRIBUTES[0]
    }];
    let refused = recorder.set_vertex_input(&VertexInput {
        bindings: &BINDINGS,
        attributes: &compressed,
    });
    assert!(
        matches!(
            refused,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "a vertex attribute's format can't be read from vertex buffers"
            )))
        ),
        "{refused:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}
