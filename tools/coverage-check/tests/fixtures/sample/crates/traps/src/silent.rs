//! Code that has no lines in a report though it was compiled.

use crate::log;

macro_rules! nothing {
    ($text:literal) => {};
}

/// Statements that leave nothing to run.
pub fn silent() -> usize {
    #[cfg(feature = "lines")]
    nothing!("no code");
    #[cfg(feature = "lines")]
    const {
        assert!(size_of::<usize>() > 0)
    };
    log("any")
}

/// A statement that is never reached.
pub fn after_panic() {
    panic!("always");
    #[cfg(feature = "lines")]
    log("never");
}

/// An enum without a variant.
pub enum Nothing {}

/// Can't be called.
pub fn impossible(value: Nothing) -> usize {
    let value = value;
    match value {}
}
