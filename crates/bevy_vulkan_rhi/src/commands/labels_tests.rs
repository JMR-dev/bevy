//! Device tests for debug labels on command lists and queues.

use core::time::Duration;

use super::{CommandError, CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::queue_selection::QueueRole;
use crate::test_support::test_device;

const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn labels_command_lists_and_queues() {
    let Some(test) = test_device("labels_command_lists_and_queues") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "labels").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.begin_label("outer", BLUE);
    recorder.insert_label("marker", BLUE);
    recorder.begin_label("inner", BLUE);
    recorder.end_label().unwrap();
    recorder.end_label().unwrap();
    let list = recorder.finish().unwrap();
    timeline.begin_label("frame", BLUE);
    timeline.insert_label("submit", BLUE);
    // SAFETY: no semaphores; the list records nothing but labels.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    timeline.end_label().unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_unbalanced_labels() {
    let Some(test) = test_device("refuses_unbalanced_labels") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    assert!(matches!(
        timeline.end_label(),
        Err(VulkanError::Command(CommandError::NoOpenLabel))
    ));
    let mut pool = CommandPool::new(&timeline, "unbalanced").unwrap();
    let mut recorder = pool.begin().unwrap();
    assert!(matches!(
        recorder.end_label(),
        Err(VulkanError::Command(CommandError::NoOpenLabel))
    ));
    recorder.begin_label("left open", BLUE);
    assert!(matches!(
        recorder.finish(),
        Err(VulkanError::Command(CommandError::LabelsOpen(1)))
    ));
    pool.reset().unwrap();
    drop((pool, timeline));
    test.finish();
}
