//! Reading what deferred operations report. Pure: no Vulkan calls.

use ash::vk;

/// What one join of a deferred operation reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinStep {
    /// The whole operation is complete.
    Complete,
    /// This thread has no more work; others are finishing the rest.
    ThreadDone,
    /// No work for this thread now, but the operation isn't complete.
    Idle,
    /// The join failed, which doesn't say whether work is left.
    Failed(vk::Result),
}

/// How a command given a deferred operation came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Creation {
    /// It finished before returning.
    Complete,
    /// Its work waits for joins.
    Deferred,
    /// It failed.
    Failed(vk::Result),
}

/// Reads one join's result.
pub fn join_step(result: Result<(), vk::Result>) -> JoinStep {
    match result {
        Ok(()) => JoinStep::Complete,
        Err(vk::Result::THREAD_DONE_KHR) => JoinStep::ThreadDone,
        Err(vk::Result::THREAD_IDLE_KHR) => JoinStep::Idle,
        Err(code) => JoinStep::Failed(code),
    }
}

/// Whether an operation whose result reads as `result` has finished, well
/// or not.
pub fn is_finished(result: Result<(), vk::Result>) -> bool {
    result != Err(vk::Result::NOT_READY)
}

/// Reads the code a deferrable command returned in place of success.
pub fn creation_outcome(code: vk::Result) -> Creation {
    match code {
        vk::Result::OPERATION_NOT_DEFERRED_KHR => Creation::Complete,
        vk::Result::OPERATION_DEFERRED_KHR => Creation::Deferred,
        code => Creation::Failed(code),
    }
}

/// How many threads to join with: no more than the operation can use or
/// the caller offers, at least one unless the operation has no work left.
pub fn join_threads(max_concurrency: u32, offered: usize) -> usize {
    if max_concurrency == 0 {
        return 0;
    }
    let usable = usize::try_from(max_concurrency).unwrap_or(usize::MAX);
    usable.min(offered).max(1)
}
