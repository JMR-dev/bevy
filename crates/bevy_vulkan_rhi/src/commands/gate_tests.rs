//! Device tests for the gate the other tests hold submissions back with.

use alloc::sync::Arc;
use core::time::Duration;
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::gate::{while_pending, Gate};
use super::{CommandList, CommandPool, QueueTimeline, Submission};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device, TestDevice};

/// Long enough for an empty list behind an open gate, and far short of the
/// time a timeline waits when it's dropped.
const WAIT: Duration = Duration::from_secs(2);

/// Submits an empty list behind `gate`.
fn submit_behind(gate: &Gate, timeline: &Arc<QueueTimeline>, list: CommandList) -> Submission {
    // SAFETY: the gate outlives the submission: it waits for the device
    // when it's dropped closed, and callers wait when they open it.
    unsafe { timeline.submit(vec![list], &[gate.wait_info()], &[]) }.unwrap()
}

/// Opens the queue's timeline and an empty list for it.
fn empty_list(test: &TestDevice) -> (Arc<QueueTimeline>, CommandPool, CommandList) {
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "gated").unwrap();
    let list = pool.begin().unwrap().finish().unwrap();
    (timeline, pool, list)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_gate_dropped_closed_lets_its_submission_finish() {
    let Some(test) = test_device("a_gate_dropped_closed_lets_its_submission_finish") else {
        return;
    };
    let (timeline, pool, list) = empty_list(&test);
    let gate = Gate::new(&test);
    let submission = submit_behind(&gate, &timeline, list);
    assert!(!timeline.is_complete(submission).unwrap());
    drop(gate);
    assert!(timeline.is_complete(submission).unwrap());
    timeline.maintain(usize::MAX);
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_panic_while_a_submission_is_held_leaves_none_waiting() {
    let Some(test) = test_device("a_panic_while_a_submission_is_held_leaves_none_waiting") else {
        return;
    };
    let (timeline, pool, list) = empty_list(&test);
    let held = AssertUnwindSafe(|| while_pending(&test, &timeline, list, || panic!("on purpose")));
    let panicked: Result<(), _> = catch_unwind(held);
    assert!(panicked.is_err());
    let submission = timeline.oldest_pending().unwrap();
    assert!(timeline.wait(submission, WAIT).unwrap());
    timeline.maintain(usize::MAX);
    drop((pool, timeline));
    test.finish();
}
