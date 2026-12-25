//! Tests what depends on the clock given to `Instant::set_elapsed`, which only exists without `std`.
//!
//! The clock belongs to the whole process, so these tests have a file of their own.

#![cfg(not(feature = "std"))]

use bevy_platform::{
    sync::atomic::{AtomicU64, Ordering},
    thread::sleep,
    time::Instant,
};
use core::time::Duration;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the clock shows next, in milliseconds.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A clock that advances by a millisecond whenever somebody looks at it.
fn clock() -> Duration {
    Duration::from_millis(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Sets the clock to `milliseconds`. The tests take turns, as long as they keep the guard.
fn set_clock(milliseconds: u64) -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    NEXT.store(milliseconds, Ordering::Relaxed);
    #[expect(unsafe_code, reason = "Setting the clock is unsafe.")]
    // SAFETY: The clock runs forward while a test has its turn, and the function always exists.
    unsafe {
        Instant::set_elapsed(clock);
    }
    turn
}

#[test]
fn now_is_what_the_clock_shows() {
    let _turn = set_clock(5000);
    let start = Instant::now();
    assert_eq!(format!("{start:?}"), "5s");
    assert_eq!(start.elapsed(), Duration::from_millis(1));
    assert_eq!(Instant::now() - start, Duration::from_millis(2));
}

#[test]
fn sleep_returns_once_the_time_is_over() {
    let _turn = set_clock(100);
    sleep(Duration::from_millis(10));
    // It started at 100, and the last look showed 110.
    assert_eq!(NEXT.load(Ordering::Relaxed), 111);
}
