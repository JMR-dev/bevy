use ash::vk;

use super::rules::{creation_outcome, is_finished, join_step, join_threads, Creation, JoinStep};

#[test]
fn joins_report_completion_a_finished_thread_idleness_or_failure() {
    assert_eq!(join_step(Ok(())), JoinStep::Complete);
    assert_eq!(
        join_step(Err(vk::Result::THREAD_DONE_KHR)),
        JoinStep::ThreadDone
    );
    assert_eq!(join_step(Err(vk::Result::THREAD_IDLE_KHR)), JoinStep::Idle);
    assert_eq!(
        join_step(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
        JoinStep::Failed(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
    );
}

#[test]
fn an_operation_is_finished_once_it_has_a_result() {
    assert!(!is_finished(Err(vk::Result::NOT_READY)));
    assert!(is_finished(Ok(())));
    assert!(is_finished(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)));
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
