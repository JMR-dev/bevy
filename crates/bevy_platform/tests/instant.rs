//! Checks that [`Instant`] calculates like the one of the standard library, which it is with the
//! `std` feature. Without it, this checks the replacement.

use bevy_platform::time::Instant;
use core::time::Duration;

const SECOND: Duration = Duration::from_secs(1);
const HOUR: Duration = Duration::from_secs(3600);

/// An instant with some time before and after it.
fn some_instant() -> Instant {
    // The processor's clock may just have started, and Miri has none.
    #[cfg(not(feature = "std"))]
    #[expect(unsafe_code, reason = "Setting the clock is unsafe.")]
    // SAFETY: A clock that stands still never runs backward, and the function always exists.
    unsafe {
        Instant::set_elapsed(|| HOUR);
    }
    Instant::now()
}

#[test]
fn measures_from_an_earlier_instant() {
    let early = some_instant();
    let late = early + 3 * SECOND;
    assert!(early < late);

    assert_eq!(late - early, 3 * SECOND);
    assert_eq!(late.duration_since(early), 3 * SECOND);
    assert_eq!(late.saturating_duration_since(early), 3 * SECOND);
    assert_eq!(late.checked_duration_since(early), Some(3 * SECOND));
    assert_eq!(early.checked_duration_since(early), Some(Duration::ZERO));
}

#[test]
fn measures_nothing_from_a_later_instant() {
    let early = some_instant();
    let late = early + 3 * SECOND;

    assert_eq!(early - late, Duration::ZERO);
    assert_eq!(early.duration_since(late), Duration::ZERO);
    assert_eq!(early.saturating_duration_since(late), Duration::ZERO);
    assert_eq!(early.checked_duration_since(late), None);
}

#[test]
fn elapsed_measures_until_now() {
    let now = some_instant();
    assert!((now - SECOND).elapsed() >= SECOND);
    assert_eq!((now + HOUR).elapsed(), Duration::ZERO);
}

#[test]
fn moves_by_a_duration() {
    let start = some_instant();
    let mut moved = start;
    moved += 3 * SECOND;
    assert_eq!(moved, start + 3 * SECOND);
    assert_eq!(start.checked_add(3 * SECOND), Some(moved));

    moved -= SECOND;
    assert_eq!(moved, start + 2 * SECOND);
    assert_eq!(moved - 2 * SECOND, start);
    assert_eq!(moved.checked_sub(2 * SECOND), Some(start));
}

#[test]
fn checked_functions_notice_an_overflow() {
    let start = some_instant();
    assert_eq!(start.checked_add(Duration::MAX), None);
    assert_eq!(start.checked_sub(Duration::MAX), None);
}

#[test]
#[should_panic(expected = "overflow when adding duration to instant")]
fn addition_panics_on_overflow() {
    let _ = some_instant() + Duration::MAX;
}

#[test]
#[should_panic(expected = "overflow when subtracting duration from instant")]
fn subtraction_panics_on_overflow() {
    let _ = some_instant() - Duration::MAX;
}
