use ash::vk;

use super::rules::{creation_outcome, join_step, join_threads, Creation, JoinStep};

#[test]
fn joins_report_completion_a_finished_thread_or_idleness() {
    assert_eq!(join_step(Ok(())), Ok(JoinStep::Complete));
    assert_eq!(
        join_step(Err(vk::Result::THREAD_DONE_KHR)),
        Ok(JoinStep::ThreadDone)
    );
    assert_eq!(
        join_step(Err(vk::Result::THREAD_IDLE_KHR)),
        Ok(JoinStep::Idle)
    );
    assert_eq!(
        join_step(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
        Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
    );
}

#[test]
fn creation_is_complete_deferred_or_failed() {
    assert_eq!(
        creation_outcome(vk::Result::OPERATION_NOT_DEFERRED_KHR),
        Creation::Complete
    );
    assert_eq!(
        creation_outcome(vk::Result::OPERATION_DEFERRED_KHR),
        Creation::Deferred
    );
    assert_eq!(
        creation_outcome(vk::Result::PIPELINE_COMPILE_REQUIRED),
        Creation::Failed(vk::Result::PIPELINE_COMPILE_REQUIRED)
    );
}

#[test]
fn threads_stay_within_the_operations_concurrency() {
    assert_eq!(join_threads(2, 8), 2);
    assert_eq!(join_threads(16, 4), 4);
    assert_eq!(join_threads(u32::MAX, 4), 4);
}

#[test]
fn at_least_one_thread_joins_unless_no_work_is_left() {
    assert_eq!(join_threads(4, 0), 1);
    assert_eq!(join_threads(0, 4), 0);
}
