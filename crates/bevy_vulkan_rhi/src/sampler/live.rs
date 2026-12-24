//! Counting the samplers that exist on a device, whichever cache made them.

use core::sync::atomic::{AtomicU32, Ordering};

use super::limits::SamplerCounts;
use super::SamplerError;

/// How many samplers exist on one device.
#[derive(Debug, Default)]
pub(crate) struct LiveSamplers {
    all: AtomicU32,
    custom_border: AtomicU32,
}

impl LiveSamplers {
    /// Counts one more sampler, with a custom border color if
    /// `custom_border`, unless the device has as many as `most` allows. Call
    /// it before making the sampler.
    pub(super) fn add(&self, most: SamplerCounts, custom_border: bool) -> Result<(), SamplerError> {
        add_one(&self.all, most.samplers)?;
        if custom_border {
            add_one(&self.custom_border, most.custom_border).inspect_err(|_| {
                self.all.fetch_sub(1, Ordering::Release);
            })?;
        }
        Ok(())
    }

    /// Counts one sampler fewer, as [`Self::add`] counted it. Call it once
    /// the sampler is destroyed, or couldn't be made.
    pub(super) fn remove(&self, custom_border: bool) {
        if custom_border {
            self.custom_border.fetch_sub(1, Ordering::Release);
        }
        self.all.fetch_sub(1, Ordering::Release);
    }
}

/// Adds one to `count` unless it is already `most`.
fn add_one(count: &AtomicU32, most: u32) -> Result<(), SamplerError> {
    count
        .try_update(Ordering::Acquire, Ordering::Relaxed, |held| {
            (held < most).then_some(held + 1)
        })
        .map(|_| ())
        .map_err(|_| SamplerError::LimitReached(most))
}
