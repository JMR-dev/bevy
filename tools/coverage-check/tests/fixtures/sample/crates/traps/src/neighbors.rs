//! Two functions right after each other that nothing calls.

use crate::log;

/// Without a condition.
pub fn first() -> usize {
    log("first")
}
#[cfg(unix)]
pub fn second() -> usize {
    log("second")
}
