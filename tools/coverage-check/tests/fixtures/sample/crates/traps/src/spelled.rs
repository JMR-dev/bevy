//! Conditions that are spelled in unusual ways.

use crate::{log, same};

/// Conditions with `true` and `false` in them.
pub fn literals() -> usize {
    same({
        #[cfg(all(true, windows))]
        log("removed");
        #[cfg(all(unix, false))]
        log("removed");
        #[cfg(any(true, windows))]
        log("compiled");
        log("any")
    })
}

/// The feature's name is a raw string.
#[cfg(feature = r"lines")]
pub fn raw() -> usize {
    log("raw")
}

macro_rules! gated {
    ($condition:meta, $name:ident) => {
        #[cfg($condition)]
        pub fn $name() -> usize {
            log("gated")
        }
    };
}

gated!(unix, compiled);
