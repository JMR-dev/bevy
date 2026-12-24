//! Device tests for graphics pipelines: an indexed triangle drawn with
//! vertex buffers and read back.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::triangle_scene::{area, pixel, viewport, TriangleScene, INSIDE, SIZE};
use super::{Pipeline, PipelineError};
use crate::commands::{CommandError, CommandPool, CommandRecorder, IndexType, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, test_device_with};

/// Records the triangle into the scene's target, counting its samples
/// in `occlusion`, then copies the target back.
///
/// # Safety
///
/// The scene's target is fresh, and no other list uses `occlusion`.
unsafe fn record_triangle(
    recorder: &mut CommandRecorder<'_>,
    scene: &TriangleScene,
    (pipeline, occlusion): (&Arc<Pipeline>, &Arc<QueryPool>),
) {
    // SAFETY: the target is fresh; the pipeline and buffers are retained.
    unsafe {
        assert!(matches!(
            recorder.draw(3, 1, 0, 0),
            Err(VulkanError::Command(CommandError::OutsideRendering(_)))
        ));
        recorder.reset_queries(occlusion, 0, 1).unwrap();
        scene.begin(recorder);
        assert!(recorder.reset_queries(occlusion, 0, 1).is_err());
        assert!(matches!(
            recorder.dispatch(1, 1, 1),
            Err(VulkanError::Command(CommandError::InsideRendering(_)))
        ));
        recorder.bind_pipeline(pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder.set_blend_constants([0.0; 4]).unwrap();
        recorder
            .set_stencil_reference(vk::StencilFaceFlags::FRONT_AND_BACK, 1)
            .unwrap();
        assert!(recorder
            .set_stencil_reference(vk::StencilFaceFlags::empty(), 1)
            .is_err());
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        recorder
            .bind_index_buffer(&scene.indices, 0, None, IndexType::U16)
            .unwrap();
        recorder.begin_query(occlusion, 0, true).unwrap();
        recorder.draw_indexed(3, 1, 0, 0, 0).unwrap();
        recorder.end_query(occlusion, 0).unwrap();
        scene.end_and_copy(recorder);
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
    let scene = TriangleScene::new(&test);
    let pipeline = scene
        .pipeline(&test, |state| {
            state.dynamic_states = &[
                vk::DynamicState::BLEND_CONSTANTS,
                vk::DynamicState::STENCIL_REFERENCE,
            ];
        })
        .unwrap();

    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "triangle").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the target is fresh.
    unsafe { record_triangle(&mut recorder, &scene, (&pipeline, &occlusion)) };
    let list = recorder.finish().unwrap();
    drop(pipeline);
    // SAFETY: no semaphores; the list is synchronized above.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let output = scene.pixels();
    assert_eq!(
        pixel(&output, SIZE / 2, SIZE / 2),
        INSIDE,
        "inside the triangle"
    );
    assert_eq!(pixel(&output, 0, 0), [0, 0, 0, 0], "outside the triangle");
    // With one sample per pixel, a precise count is the pixels drawn.
    let covered = output
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] != 0)
        .count();
    // SAFETY: the finished submission reset the query first.
    let samples = unsafe { occlusion.results(0, 1) }.unwrap()[0]
        .clone()
        .unwrap()[0];
    assert_eq!(samples, covered as u64);
    timeline.maintain(usize::MAX);
    drop((pool, timeline, occlusion, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_graphics_state_the_device_lacks() {
    let Some(test) = test_device("refuses_graphics_state_the_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let lines = scene.pipeline(&test, |state| {
        state.rasterization.polygon_mode = vk::PolygonMode::LINE;
    });
    assert!(matches!(
        lines,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "fillModeNonSolid"
        )))
    ));
    let no_vertex = scene.pipeline(&test, |state| state.stages = &state.stages[1..]);
    assert!(matches!(
        no_vertex,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop(scene);
    test.finish();
}
