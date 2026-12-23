//! What every transfer needs: a place in the list where transfers may
//! record, and something to do.

use ash::vk::QueueFlags as Queues;

use super::{CommandError, CommandRecorder};

impl CommandRecorder<'_> {
    /// Checks a transfer may record here: outside video coding and
    /// rendering, on a queue family with one of `any_of`.
    pub(super) fn require_transfer(&self, any_of: Queues) -> Result<(), CommandError> {
        self.outside_video_coding()?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("transfers"));
        }
        self.require_queue(any_of)
    }
}

/// Checks a transfer has at least one of `regions` to work on.
pub(super) fn check_regions<T>(regions: &[T]) -> Result<(), CommandError> {
    if regions.is_empty() {
        return Err(CommandError::Invalid(
            "a transfer names at least one region",
        ));
    }
    Ok(())
}
