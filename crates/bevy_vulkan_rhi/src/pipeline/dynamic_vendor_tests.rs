//! Device tests for discard rectangles, viewport W scaling, exclusive
//! scissors, attachment feedback loops, sample locations, dynamic
//! rendering local read and the multisample queries.

use ash::vk;
use ash::vk::DynamicState as S;

use super::triangle_scene::{pixel, submit_and_wait, TriangleScene, INSIDE, SIZE};
use super::{PipelineError, ViewportExtras};
use crate::commands::{
    CommandError, CommandPool, InputAttachmentIndices, QueueTimeline, SampleLocations,
};
use crate::device::{extension_properties, mixed_samples, sample_location_grid};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, support_for, test_device, test_device_with};

/// Around the target's center, inside the triangle.
const CENTER: vk::Rect2D = vk::Rect2D {
    offset: vk::Offset2D { x: 24, y: 24 },
    extent: vk::Extent2D {
        width: 16,
        height: 16,
    },
};
/// A pixel inside the triangle, below `CENTER`.
const BELOW_CENTER: (u32, u32) = (32, 44);
const NOWHERE: vk::Rect2D = vk::Rect2D {
    offset: vk::Offset2D { x: 0, y: 0 },
    extent: vk::Extent2D {
        width: 0,
        height: 0,
    },
};
const NO_SCALING: vk::ViewportWScalingNV = vk::ViewportWScalingNV {
    xcoeff: 0.0,
    ycoeff: 0.0,
};

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn discards_what_dynamic_rectangles_cover() {
    let name = "discards_what_dynamic_rectangles_cover";
    let extensions = [
        ash::ext::discard_rectangles::NAME,
        ash::nv::clip_space_w_scaling::NAME,
        ash::nv::scissor_exclusive::NAME,
    ];
    if support_for(name, &extensions, &["exclusiveScissor"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable(|f: vk::PhysicalDeviceExclusiveScissorFeaturesNV| f.exclusive_scissor(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| {
            // The static mode keeps only what the rectangle covers; the
            // dynamic one below discards it instead.
            state.viewport_extras = ViewportExtras {
                discard_rectangles: Some((vk::DiscardRectangleModeEXT::INCLUSIVE, &[NOWHERE])),
                w_scalings: Some(&[NO_SCALING]),
                exclusive_scissors: Some(&[NOWHERE]),
            };
            state.dynamic_states = &[
                S::DISCARD_RECTANGLE_EXT,
                S::DISCARD_RECTANGLE_ENABLE_EXT,
                S::DISCARD_RECTANGLE_MODE_EXT,
                S::VIEWPORT_W_SCALING_NV,
                S::EXCLUSIVE_SCISSOR_NV,
                S::EXCLUSIVE_SCISSOR_ENABLE_NV,
            ];
        })
        .unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        recorder.set_discard_rectangles(0, &[CENTER]).unwrap();
        recorder.set_discard_rectangle_enable(true).unwrap();
        recorder
            .set_discard_rectangle_mode(vk::DiscardRectangleModeEXT::EXCLUSIVE)
            .unwrap();
        recorder.set_viewport_w_scalings(0, &[NO_SCALING]).unwrap();
        recorder.set_exclusive_scissors(0, &[NOWHERE]).unwrap();
        recorder.set_exclusive_scissor_enables(0, &[false]).unwrap();
    });
    let output = scene.pixels();
    assert_eq!(
        pixel(&output, SIZE / 2, SIZE / 2),
        [0, 0, 0, 0],
        "discarded"
    );
    assert_eq!(pixel(&output, BELOW_CENTER.0, BELOW_CENTER.1), INSIDE);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn draws_with_feedback_loops_sample_locations_and_local_read() {
    let name = "draws_with_feedback_loops_sample_locations_and_local_read";
    let extensions = [
        ash::ext::attachment_feedback_loop_dynamic_state::NAME,
        ash::ext::sample_locations::NAME,
        ash::khr::dynamic_rendering_local_read::NAME,
    ];
    let features = [
        "attachmentFeedbackLoopDynamicState",
        "dynamicRenderingLocalRead",
    ];
    if support_for(name, &extensions, &features).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request.features.enable(
        |f: vk::PhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT| {
            f.attachment_feedback_loop_dynamic_state(true)
        },
    );
    request.features.enable(
        |f: vk::PhysicalDeviceDynamicRenderingLocalReadFeaturesKHR| {
            f.dynamic_rendering_local_read(true)
        },
    );
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let one = vk::SampleCountFlags::TYPE_1;
    let counts = extension_properties::<vk::PhysicalDeviceSampleLocationsPropertiesEXT>(
        &test.device,
        ash::ext::sample_locations::NAME,
    )
    .unwrap()
    .sample_location_sample_counts;
    // lavapipe offers custom locations only for multisampled rendering.
    let locations_at_one = counts.contains(one);
    if !locations_at_one {
        skip(
            name,
            &"no sample locations at one sample; that part is left out",
        );
    }
    let dynamic: &[S] = if locations_at_one {
        &[
            S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
            S::SAMPLE_LOCATIONS_EXT,
        ]
    } else {
        &[S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT]
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| {
            state.dynamic_states = dynamic;
        })
        .unwrap();
    let center = [vk::SampleLocationEXT { x: 0.5, y: 0.5 }];
    let locations = SampleLocations {
        per_pixel: one,
        grid: vk::Extent2D {
            width: 1,
            height: 1,
        },
        locations: &center,
    };
    scene.draw_with(&test, &pipeline, |recorder| {
        let refused = recorder.set_attachment_feedback_loop_enable(vk::ImageAspectFlags::COLOR);
        assert!(refused.is_err(), "needs attachmentFeedbackLoopLayout");
        recorder
            .set_attachment_feedback_loop_enable(vk::ImageAspectFlags::empty())
            .unwrap();
        for per_pixel in [vk::SampleCountFlags::empty(), one | counts] {
            let refused = recorder.set_sample_locations(&SampleLocations {
                per_pixel,
                ..locations
            });
            assert!(
                matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::SampleCount(
                        "name one sample count"
                    )))
                ),
                "{per_pixel:?}: {refused:?}"
            );
        }
        if locations_at_one {
            recorder.set_sample_locations(&locations).unwrap();
        }
        assert!(recorder
            .set_rendering_attachment_locations(&[0, 0])
            .is_err());
        recorder.set_rendering_attachment_locations(&[0]).unwrap();
        let indices = InputAttachmentIndices {
            colors: &[0],
            ..InputAttachmentIndices::default()
        };
        recorder
            .set_rendering_input_attachment_indices(&indices)
            .unwrap();
    });
    let output = scene.pixels();
    assert_eq!(pixel(&output, SIZE / 2, SIZE / 2), INSIDE);
    if locations_at_one {
        let grid = sample_location_grid(&test.device, one).unwrap();
        assert!(grid.width >= 1 && grid.height >= 1);
    }
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sample_locations_are_for_one_sample_count() {
    let name = "sample_locations_are_for_one_sample_count";
    let extension = ash::ext::sample_locations::NAME;
    if support_for(name, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let two = vk::SampleCountFlags::TYPE_2 | vk::SampleCountFlags::TYPE_4;
    let undefined = vk::SampleCountFlags::from_raw(1 << 7);
    for samples in [vk::SampleCountFlags::empty(), two, undefined] {
        let grid = sample_location_grid(&test.device, samples);
        assert_eq!(grid, None, "{samples:?}");
    }
    assert!(sample_location_grid(&test.device, vk::SampleCountFlags::TYPE_4).is_some());

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "sample counts").unwrap();
    let mut recorder = pool.begin().unwrap();
    for per_pixel in [vk::SampleCountFlags::empty(), two] {
        let refused = recorder.set_sample_locations(&SampleLocations {
            per_pixel,
            grid: vk::Extent2D {
                width: 1,
                height: 1,
            },
            locations: &[],
        });
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::SampleCount(
                    "name one sample count"
                )))
            ),
            "{refused:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn lists_the_sample_count_mixes_the_device_supports() {
    let name = "lists_the_sample_count_mixes_the_device_supports";
    let extension = ash::nv::coverage_reduction_mode::NAME;
    if support_for(name, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let mixes = mixed_samples(&test.device).unwrap().unwrap();
    assert!(!mixes.is_empty());
    for mix in &mixes {
        let rasterization = mix.rasterization_samples.as_raw();
        assert_eq!(rasterization.count_ones(), 1, "{mix:?}");
        // Each listed mix rasterizes at least as many samples as it keeps.
        assert!(mix.color_samples.as_raw() <= rasterization, "{mix:?}");
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_vendor_state_the_device_lacks() {
    let Some(test) = test_device("refuses_vendor_state_the_device_lacks") else {
        return;
    };
    assert_eq!(mixed_samples(&test.device).unwrap(), None);
    assert_eq!(
        sample_location_grid(&test.device, vk::SampleCountFlags::TYPE_1),
        None
    );
    let scene = TriangleScene::new(&test);
    let discard = scene.pipeline(&test, |state| {
        state.viewport_extras.discard_rectangles =
            Some((vk::DiscardRectangleModeEXT::EXCLUSIVE, &[CENTER]));
    });
    assert!(matches!(
        discard,
        Err(VulkanError::Pipeline(PipelineError::NeedsExtension(_)))
    ));
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "vendor refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let extension = |result: Result<(), VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        )
    };
    assert!(extension(recorder.set_discard_rectangles(0, &[CENTER])));
    assert!(extension(recorder.set_discard_rectangle_enable(true)));
    assert!(extension(
        recorder.set_viewport_w_scalings(0, &[NO_SCALING])
    ));
    assert!(matches!(
        recorder.set_exclusive_scissors(0, &[CENTER]),
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(
            "exclusiveScissor"
        )))
    ));
    assert!(matches!(
        recorder.set_attachment_feedback_loop_enable(vk::ImageAspectFlags::PLANE_0),
        Err(VulkanError::Command(CommandError::Invalid(_)))
    ));
    assert!(matches!(
        recorder.set_rendering_attachment_locations(&[0]),
        Err(VulkanError::Command(CommandError::FeatureNotEnabled(
            "dynamicRenderingLocalRead"
        )))
    ));
    submit_and_wait(&timeline, recorder.finish().unwrap());
    drop((pool, timeline, scene));
    test.finish();
}
