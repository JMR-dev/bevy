//! What device tests of acceleration structures and micromaps check with:
//! results against what is expected of them, all reported at once, and
//! objects that something may still keep alive.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use super::BufferSlice;
use crate::buffer::Buffer;
use crate::error::VulkanError;

/// `buffer` from its first 256-byte aligned address on, which suits every
/// input of a build, and serialized data.
pub(crate) fn from_aligned_address(buffer: &Arc<Buffer>) -> BufferSlice<'_> {
    let address = buffer.device_address().unwrap();
    BufferSlice {
        buffer,
        offset: address.next_multiple_of(256) - address,
    }
}

/// The results that differ from what a test expects of them, collected so
/// that one run reports them all.
#[derive(Default)]
pub(crate) struct Mismatches(Vec<String>);

impl Mismatches {
    /// Notes `what` unless `result` is the refusal `expected`. Not every
    /// error compares, so their debug forms do.
    pub(crate) fn refused<T>(
        &mut self,
        what: &str,
        result: Result<T, VulkanError>,
        expected: impl Into<VulkanError>,
    ) {
        let expected = format!("{:?}", expected.into());
        match result {
            Err(error) if format!("{error:?}") == expected => {}
            Err(error) => self.note(what, &expected, &format!("{error:?}")),
            Ok(_) => self.note(what, &expected, "accepted"),
        }
    }

    /// Notes `what` if `result` is a refusal.
    pub(crate) fn accepted<T>(&mut self, what: &str, result: Result<T, VulkanError>) {
        if let Err(error) = result {
            self.note(what, "accepted", &format!("{error:?}"));
        }
    }

    fn note(&mut self, what: &str, expected: &str, got: &str) {
        self.0
            .push(format!("{what}: expected {expected}, got {got}"));
    }

    #[track_caller]
    pub(crate) fn assert_none(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

/// Objects that something may still keep alive, by name.
#[derive(Default)]
pub(crate) struct Watched(Vec<(&'static str, Box<dyn Fn() -> bool>)>);

impl Watched {
    /// Watches `kept` under `name`, without keeping it alive.
    pub(crate) fn watch<T: 'static>(&mut self, name: &'static str, kept: &Arc<T>) {
        let weak = Arc::downgrade(kept);
        self.0
            .push((name, Box::new(move || weak.strong_count() > 0)));
    }

    /// The names of everything watched.
    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.0.iter().map(|(name, _)| *name).collect()
    }

    /// The names of what is still alive.
    pub(crate) fn alive(&self) -> Vec<&'static str> {
        let alive = self.0.iter().filter(|(_, is_alive)| is_alive());
        alive.map(|(name, _)| *name).collect()
    }
}
