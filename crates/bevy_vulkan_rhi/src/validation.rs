//! What the validation layer is asked to check, and a per-instance log of what it found.

use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ffi::CStr;
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

/// Environment variable naming extra validation to turn on, comma-separated:
/// `gpuav` (GPU-assisted validation) and `best_practices`.
pub const VALIDATION_EXTRA_ENV: &str = "BEVY_VULKAN_VALIDATION_EXTRA";

/// How many recent error message IDs a [`ValidationLog`] keeps.
pub const RECENT_ID_CAPACITY: usize = 64;

/// Checks beyond core and synchronization validation. Both are slow, so they're opt-in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidationExtras {
    /// Instruments shaders to catch out-of-bounds and descriptor errors on the GPU.
    pub gpu_assisted: bool,
    /// Reports legal but slow usage, as warnings.
    pub best_practices: bool,
}

/// A name in [`VALIDATION_EXTRA_ENV`] that isn't a known extra.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown validation extra {0:?}; expected `gpuav` or `best_practices`")]
pub struct UnknownValidationExtra(pub String);

impl ValidationExtras {
    /// Parses a comma-separated list such as `gpuav,best_practices`.
    pub fn parse(value: &str) -> Result<Self, UnknownValidationExtra> {
        let mut extras = Self::default();
        for name in value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            match name.to_ascii_lowercase().as_str() {
                "gpuav" => extras.gpu_assisted = true,
                "best_practices" => extras.best_practices = true,
                _ => return Err(UnknownValidationExtra(name.to_string())),
            }
        }
        Ok(extras)
    }
}

/// Names of the Khronos layer's boolean settings to switch on, in a fixed order.
pub fn layer_bool_settings(sync: bool, extras: ValidationExtras) -> Vec<&'static CStr> {
    let wanted = [
        (sync, c"validate_sync"),
        (extras.gpu_assisted, c"gpuav_enable"),
        (extras.best_practices, c"validate_best_practices"),
    ];
    wanted
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
}

/// Validation errors reported for one instance.
///
/// Shared through an `Arc`, so it stays readable after the instance is destroyed.
#[derive(Debug, Default)]
pub struct ValidationLog {
    errors: AtomicU32,
    recent_ids: Mutex<VecDeque<String>>,
}

impl ValidationLog {
    /// Records one validation error and its message ID (a VUID), if it has one.
    pub fn record_error(&self, message_id: Option<&str>) {
        self.errors.fetch_add(1, Ordering::Relaxed);
        let mut recent = self.lock_recent();
        if recent.len() == RECENT_ID_CAPACITY {
            recent.pop_front();
        }
        recent.push_back(message_id.unwrap_or("<no id>").to_string());
    }

    /// Errors recorded so far.
    pub fn error_count(&self) -> u32 {
        self.errors.load(Ordering::Relaxed)
    }

    /// Message IDs of the most recent errors, oldest first.
    pub fn recent_error_ids(&self) -> Vec<String> {
        self.lock_recent().iter().cloned().collect()
    }

    /// Returns and clears the recent message IDs, keeping the count.
    pub fn take_recent_error_ids(&self) -> Vec<String> {
        self.lock_recent().drain(..).collect()
    }

    fn lock_recent(&self) -> std::sync::MutexGuard<'_, VecDeque<String>> {
        // A panic while holding the lock can't leave the queue half-updated in a way
        // that matters for a diagnostic list, so keep using it.
        self.recent_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_no_extras_from_an_empty_value() {
        assert_eq!(ValidationExtras::parse(""), Ok(ValidationExtras::default()));
    }

    #[test]
    fn parses_comma_separated_extras_ignoring_spaces_and_case() {
        let extras = ValidationExtras::parse(" GPUAV , best_practices");
        assert_eq!(
            extras,
            Ok(ValidationExtras {
                gpu_assisted: true,
                best_practices: true,
            })
        );
    }

    #[test]
    fn rejects_unknown_extras_by_name() {
        assert_eq!(
            ValidationExtras::parse("gpuav,printf"),
            Err(UnknownValidationExtra("printf".into()))
        );
    }

    #[test]
    fn settings_are_empty_without_sync_or_extras() {
        assert!(layer_bool_settings(false, ValidationExtras::default()).is_empty());
    }

    #[test]
    fn settings_list_sync_then_each_requested_extra() {
        let extras = ValidationExtras {
            gpu_assisted: true,
            best_practices: true,
        };
        let names: Vec<_> = layer_bool_settings(true, extras)
            .into_iter()
            .map(|name| name.to_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["validate_sync", "gpuav_enable", "validate_best_practices"]
        );
    }

    #[test]
    fn log_counts_errors_and_keeps_their_ids() {
        let log = ValidationLog::default();
        log.record_error(Some("VUID-a"));
        log.record_error(None);
        assert_eq!(log.error_count(), 2);
        assert_eq!(log.recent_error_ids(), ["VUID-a", "<no id>"]);
    }

    #[test]
    fn log_keeps_only_the_most_recent_ids() {
        let log = ValidationLog::default();
        for index in 0..RECENT_ID_CAPACITY + 3 {
            log.record_error(Some(&format!("VUID-{index}")));
        }
        let ids = log.recent_error_ids();
        assert_eq!(ids.len(), RECENT_ID_CAPACITY);
        assert_eq!(ids[0], "VUID-3");
        assert_eq!(log.error_count(), RECENT_ID_CAPACITY as u32 + 3);
    }

    #[test]
    fn taking_ids_clears_them_but_keeps_the_count() {
        let log = ValidationLog::default();
        log.record_error(Some("VUID-a"));
        assert_eq!(log.take_recent_error_ids(), ["VUID-a"]);
        assert!(log.recent_error_ids().is_empty());
        assert_eq!(log.error_count(), 1);
    }
}
