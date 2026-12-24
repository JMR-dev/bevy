//! Device tests for the extended dynamic state 3 setters whose values
//! come from other extensions: depth clipping, sample locations, provoking
//! vertices, advanced blending and the rasterized stream.

use ash::vk;
use ash::vk::DynamicState as S;

use super::dynamic_eds3_tests::{eds3_request, unset};
use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE};
use crate::commands::{CommandError, CommandPool, QueueTimeline};
use crate::device::extension_properties;
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, support_for, test_device, test_device_with};

/// The states the first test leaves dynamic, in the order it sets them.
const CLIP_STATES: [S; 6] = [
    S::DEPTH_CLIP_ENABLE_EXT,
    S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT,
    S::SAMPLE_LOCATIONS_ENABLE_EXT,
    S::PROVOKING_VERTEX_MODE_EXT,
    S::COLOR_BLEND_ENABLE_EXT,
    S::COLOR_BLEND_ADVANCED_EXT,
];

/// Blending that keeps what the target holds.
const KEEP_TARGET: vk::ColorBlendAdvancedEXT = vk::ColorBlendAdvancedEXT {
    advanced_blend_op: vk::BlendOp::DST_EXT,
    src_premultiplied: vk::TRUE,
    dst_premultiplied: vk::TRUE,
    blend_overlap: vk::BlendOverlapEXT::UNCORRELATED,
    clamp_results: vk::FALSE,
};

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_eds3_clip_and_advanced_blend_state() {
    let name = "draws_with_eds3_clip_and_advanced_blend_state";
    let extensions = [
        ash::ext::extended_dynamic_state3::NAME,
        ash::ext::depth_clip_enable::NAME,
        ash::ext::depth_clip_control::NAME,
        ash::ext::sample_locations::NAME,
        ash::ext::provoking_vertex::NAME,
        ash::ext::blend_operation_advanced::NAME,
    ];
    let features = [
        "extendedDynamicState3DepthClipEnable",
        "extendedDynamicState3DepthClipNegativeOneToOne",
        "extendedDynamicState3SampleLocationsEnable",
        "extendedDynamicState3ProvokingVertexMode",
        "extendedDynamicState3ColorBlendEnable",
        "extendedDynamicState3ColorBlendAdvanced",
        "depthClipEnable",
        "depthClipControl",
        "provokingVertexLast",
    ];
    let Some(support) = support_for(name, &extensions, &features) else {
        return;
    };
    let mut request = eds3_request(&extensions, &support);
    request
        .features
        .enable(|f: vk::PhysicalDeviceDepthClipEnableFeaturesEXT| f.depth_clip_enable(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceDepthClipControlFeaturesEXT| f.depth_clip_control(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceProvokingVertexFeaturesEXT| f.provoking_vertex_last(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let advanced = extension_properties::<vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT>(
        &test.device,
        ash::ext::blend_operation_advanced::NAME,
    )
    .unwrap();
    if advanced.advanced_blend_all_operations != vk::TRUE {
        skip(name, &"the device can't blend with DST_EXT");
        return test.finish();
    }
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| state.dynamic_states = &CLIP_STATES)
        .unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        // The first state still unset shows each setter set its own.
        assert_eq!(unset(recorder), Some(S::DEPTH_CLIP_ENABLE_EXT));
        recorder.set_depth_clip_enable(false).unwrap();
        assert_eq!(unset(recorder), Some(S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT));
        recorder.set_depth_clip_negative_one_to_one(true).unwrap();
        assert_eq!(unset(recorder), Some(S::SAMPLE_LOCATIONS_ENABLE_EXT));
        recorder.set_sample_locations_enable(false).unwrap();
        assert_eq!(unset(recorder), Some(S::PROVOKING_VERTEX_MODE_EXT));
        let last = vk::ProvokingVertexModeEXT::LAST_VERTEX;
        recorder.set_provoking_vertex_mode(last).unwrap();
        recorder.set_color_blend_enable(0, &[true]).unwrap();
        assert_eq!(unset(recorder), Some(S::COLOR_BLEND_ADVANCED_EXT));
        recorder
            .set_color_blend_advanced(0, &[KEEP_TARGET])
            .unwrap();
    });
    let output = scene.pixels();
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), [0; 4]);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_a_dynamic_rasterization_stream() {
    let name = "draws_with_a_dynamic_rasterization_stream";
    let extensions = [
        ash::ext::extended_dynamic_state3::NAME,
        ash::ext::transform_feedback::NAME,
    ];
    let features = [
        "extendedDynamicState3RasterizationStream",
        "transformFeedback",
    ];
    let Some(support) = support_for(name, &extensions, &features) else {
        return;
    };
    let mut request = eds3_request(&extensions, &support);
    request
        .features
        .enable(|f: vk::PhysicalDeviceTransformFeedbackFeaturesEXT| f.transform_feedback(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let streams = extension_properties::<vk::PhysicalDeviceTransformFeedbackPropertiesEXT>(
        &test.device,
        ash::ext::transform_feedback::NAME,
    )
    .unwrap()
    .max_transform_feedback_streams;
    let scene = TriangleScene::new(&test);
    const STATES: [S; 1] = [S::RASTERIZATION_STREAM_EXT];
    let pipeline = scene
        .pipeline(&test, |state| state.dynamic_states = &STATES)
        .unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        let refused = recorder.set_rasterization_stream(streams);
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::OverLimit {
                    what: "maxTransformFeedbackStreams",
                    ..
                }))
            ),
            "{refused:?}"
        );
        assert_eq!(unset(recorder), Some(S::RASTERIZATION_STREAM_EXT));
        recorder.set_rasterization_stream(0).unwrap();
    });
    let output = scene.pixels();
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), INSIDE);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_clip_and_blend_state_the_device_lacks() {
    let Some(test) = test_device("refuses_clip_and_blend_state_the_device_lacks") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "clip refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let last = vk::ProvokingVertexModeEXT::LAST_VERTEX;
    let refusals = [
        (recorder.set_rasterization_stream(0), "transformFeedback"),
        (recorder.set_depth_clip_enable(true), "depthClipEnable"),
        (
            recorder.set_depth_clip_negative_one_to_one(true),
            "depthClipControl",
        ),
        (
            recorder.set_sample_locations_enable(true),
            "extendedDynamicState3SampleLocationsEnable",
        ),
        (
            recorder.set_provoking_vertex_mode(last),
            "provokingVertexLast",
        ),
        (
            recorder.set_color_blend_advanced(0, &[KEEP_TARGET]),
            "VK_EXT_blend_operation_advanced",
        ),
    ];
    for (refused, needed) in refusals {
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!("this needs {needed} enabled")
        );
    }
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}
