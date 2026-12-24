//! Checks that a display or mode is one the GPU has, since the driver may
//! crash on any other handle.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::query::Displays;
use super::rules::DisplayError;
use crate::error::VulkanError;

/// The modes handed out so far, each with its display. A mode can get a new
/// handle every time it is listed, so listing again can't tell whether a
/// handle is good.
#[derive(Default)]
pub(super) struct KnownModes(Mutex<HashSet<(vk::DisplayKHR, vk::DisplayModeKHR)>>);

impl KnownModes {
    pub(super) fn lock(&self) -> MutexGuard<'_, HashSet<(vk::DisplayKHR, vk::DisplayModeKHR)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Displays {
    /// Refuses a display the GPU doesn't list.
    pub(super) fn check_display(&self, display: vk::DisplayKHR) -> Result<(), VulkanError> {
        let displays = self.displays()?;
        if displays.iter().any(|info| info.display == display) {
            Ok(())
        } else {
            Err(DisplayError::Unsupported("display").into())
        }
    }

    /// Refuses a mode that wasn't handed out here for `display`.
    pub(super) fn check_mode(
        &self,
        display: vk::DisplayKHR,
        mode: vk::DisplayModeKHR,
    ) -> Result<(), DisplayError> {
        if self.known_modes.lock().contains(&(display, mode)) {
            Ok(())
        } else {
            Err(DisplayError::Unsupported("mode"))
        }
    }

    /// Refuses a mode that wasn't handed out here for any display.
    pub(super) fn check_any_mode(&self, mode: vk::DisplayModeKHR) -> Result<(), DisplayError> {
        let known = self.known_modes.lock();
        if known.iter().any(|&(_, known)| known == mode) {
            Ok(())
        } else {
            Err(DisplayError::Unsupported("mode"))
        }
    }
}
