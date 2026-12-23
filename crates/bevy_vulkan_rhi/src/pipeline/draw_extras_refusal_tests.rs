//! Device tests for the draw extras' refusals: misplaced arguments,
//! missing usages, conditional rendering scopes, and missing features.

use ash::vk;

use super::draw_extras_tests::{draw_extras_device, words_buffer};
use super::triangle_scene::{area, viewport, TriangleScene};
use crate::commands::{CommandError, CommandPool, IndirectDraws, QueueTimeline, SecondaryUsage};
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::test_device;

fn refused(result: Result<(), VulkanError>) -> CommandError {
    match result {
        Err(VulkanError::Command(error)) => error,
        other => panic!("expected a command refusal, got {other:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_misplaced_arguments_and_scopes() {
    let Some(test) = draw_extras_device("refuses_misplaced_arguments_and_scopes") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let args = words_buffer(&test, "args", indirect, &[3, 1, 0, 0]);
    let predicate = words_buffer(
        &test,
        "predicate",
        vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT,
        &[1],
    );
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    // SAFETY: every draw below is refused before recording; the target is
    // fresh, and conditional rendering reads a value written before any
    // submission.
    unsafe {
        let one = IndirectDraws::one(0);
        assert!(matches!(
            refused(recorder.draw_indirect(&args, one)),
            CommandError::OutsideRendering(_)
        ));
        recorder
            .begin_conditional_rendering(&predicate, 0, false)
            .unwrap();
        scene.begin(&mut recorder);
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        assert!(matches!(
            refused(recorder.end_conditional_rendering()),
            CommandError::WrongScope("conditional rendering")
        ));
        assert!(matches!(
            refused(recorder.draw_indirect(&scene.vertices, one)),
            CommandError::MissingUsage(_)
        ));
        let cases = [
            (IndirectDraws::one(2), "misaligned"),
            (IndirectDraws::one(4), "out of range"),
        ];
        for (draws, name) in cases {
            let error = refused(recorder.draw_indirect(&args, draws));
            assert!(
                matches!(
                    error,
                    CommandError::Misaligned(_) | CommandError::OutOfRange { .. }
                ),
                "{name}: {error:?}"
            );
        }
        let short_stride = IndirectDraws { stride: 8, ..one };
        assert!(matches!(
            refused(recorder.draw_indirect_count(&args, short_stride, &args, 0)),
            CommandError::Invalid(_)
        ));
        assert!(matches!(
            refused(recorder.begin_conditional_rendering(&args, 0, false)),
            CommandError::MissingUsage(_)
        ));
        recorder.end_rendering();
    }
    recorder.end_conditional_rendering().unwrap();
    // SAFETY: the predicate was written before any submission.
    unsafe { recorder.begin_conditional_rendering(&predicate, 0, true) }.unwrap();
    assert!(matches!(
        recorder.finish(),
        Err(VulkanError::Command(CommandError::StillActive(_)))
    ));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_draw_extras_the_device_lacks() {
    let Some(test) = test_device("refuses_draw_extras_the_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let args = words_buffer(&test, "args", indirect, &[3, 1, 0, 0, 3, 1, 0, 0]);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "missing features").unwrap();
    let mut recorder = pool.begin().unwrap();
    let two = IndirectDraws {
        offset: 0,
        count: 2,
        stride: 16,
    };
    let ranges = [vk::MultiDrawInfoEXT {
        first_vertex: 0,
        vertex_count: 3,
    }];
    // SAFETY: every call below is refused before recording; the target is
    // fresh.
    unsafe {
        scene.begin(&mut recorder);
        recorder.bind_pipeline(&pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        let cases = [
            (recorder.draw_indirect(&args, two), "multiDrawIndirect"),
            (
                recorder.draw_indirect_count(&args, two, &args, 0),
                "drawIndirectCount",
            ),
            (recorder.draw_multi(&ranges, 1, 0), "multiDraw"),
            (
                recorder.begin_conditional_rendering(&args, 0, false),
                "conditionalRendering",
            ),
            (
                recorder.draw_indirect_byte_count((1, 0), (&args, 0), 0, 24),
                "transformFeedback",
            ),
            (
                recorder.begin_transform_feedback(0, &[]),
                "transformFeedback",
            ),
        ];
        for (result, feature) in cases {
            assert!(
                matches!(refused(result), CommandError::FeatureNotEnabled(f) if f == feature),
                "{feature}"
            );
        }
        recorder.end_rendering();
    }
    recorder.finish().unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn active_conditional_rendering_refuses_secondary_lists() {
    let name = "active_conditional_rendering_refuses_secondary_lists";
    let Some(test) = draw_extras_device(name) else {
        return;
    };
    let usage = vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT;
    let predicate = words_buffer(&test, "predicate", usage, &[1]);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut secondaries = CommandPool::new(&timeline, "secondary").unwrap();
    let mut secondary = || {
        let recorder = secondaries.begin_secondary(&SecondaryUsage::Standalone);
        recorder.unwrap().finish().unwrap()
    };
    let (refused_list, list) = (secondary(), secondary());
    let mut pool = CommandPool::new(&timeline, "primary").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the predicate was written before any submission, and the
    // secondary lists are empty.
    unsafe {
        recorder
            .begin_conditional_rendering(&predicate, 0, false)
            .unwrap();
        assert!(matches!(
            refused(recorder.execute_commands(vec![refused_list])),
            CommandError::StillActive("conditional rendering")
        ));
        recorder.end_conditional_rendering().unwrap();
        recorder.execute_commands(vec![list]).unwrap();
    }
    recorder.finish().unwrap();
    test.finish();
}
