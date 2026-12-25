//! Checks which code of Bevy's crates no measured run executed or compiled,
//! against a list of approved exceptions. See the README for how to use it.

extern crate alloc;

pub mod check;
pub mod condition;
pub mod crates;
pub mod error;
pub mod evidence;
pub mod exceptions;
pub mod lcov;
pub mod record;
pub mod source;
pub mod sources;
