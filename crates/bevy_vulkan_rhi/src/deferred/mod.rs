//! Deferred host operations: work a driver hands back to the application's
//! threads, such as compiling ray tracing pipelines in parallel.

#[expect(
    unsafe_code,
    reason = "creates, joins and destroys deferred operations"
)]
mod operation;
mod rules;
#[cfg(test)]
mod rules_tests;

pub(crate) use self::operation::ClaimedOperation;
pub use self::operation::DeferredOperation;

/// Why a deferred operation couldn't be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DeferredError {
    /// `VK_KHR_deferred_host_operations` isn't enabled.
    #[error("deferred host operations aren't enabled")]
    NotEnabled,
}
