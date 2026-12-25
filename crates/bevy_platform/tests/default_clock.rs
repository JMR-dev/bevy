//! Tests `Instant` without `std` before anybody called `Instant::set_elapsed`.
//!
//! The clock belongs to the whole process, so this has a file of its own.

#![cfg(not(feature = "std"))]

use bevy_platform::time::Instant;

/// Says nothing about the speed of the clock, which counts the processor's ticks and takes them
/// for nanoseconds.
#[cfg(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
#[cfg_attr(miri, ignore = "Miri has no processor with a clock.")]
fn the_processors_clock_runs() {
    const ATTEMPTS: usize = 10_000_000;
    let start = Instant::now();
    assert!((0..ATTEMPTS).any(|_| Instant::now() > start));
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
#[test]
#[should_panic(expected = "An elapsed time getter has not been provided to `Instant`")]
fn other_processors_need_a_clock() {
    let _ = Instant::now();
}
