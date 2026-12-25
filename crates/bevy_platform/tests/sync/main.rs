//! Checks that [`bevy_platform::sync`] behaves like [`std::sync`].
//!
//! With the `std` feature, both are the same types, so that run shows that the standard library
//! does what is expected here. The same tests without the feature check the replacements:
//!
//! ```sh
//! cargo test -p bevy_platform --no-default-features
//! ```

extern crate alloc;

mod barrier;
mod lazy_lock;
mod mutex;
mod once;
mod once_lock;
mod poison;
mod rwlock;

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// Enough for them to get in each other's way, and few enough for Miri.
const THREADS: usize = 4;

/// Whether `action` panics.
fn panics(action: impl FnOnce()) -> bool {
    catch_unwind(AssertUnwindSafe(action)).is_err()
}

/// Returns once `calls` has counted all threads, and gives them time to go on.
fn wait_for_all(calls: &AtomicUsize) {
    while calls.load(Ordering::Relaxed) < THREADS {
        thread::yield_now();
    }
    for _ in 0..THREADS {
        thread::yield_now();
    }
}
