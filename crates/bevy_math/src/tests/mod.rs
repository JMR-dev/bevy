//! Tests of the crate's documentation, with expected values that follow from the math.

mod directions;
mod isometries;
mod numbers;
#[cfg(feature = "bevy_reflect")]
mod reflection;
#[cfg(feature = "rand")]
mod sampling;
mod vector_spaces;

/// The rounding errors of a few operations on numbers below 100, with some room.
const TOLERANCE: f32 = 1e-5;

#[track_caller]
fn assert_close(actual: impl Into<crate::Vec3>, expected: impl Into<crate::Vec3>, context: &str) {
    let (actual, expected) = (actual.into(), expected.into());
    assert!(
        actual.abs_diff_eq(expected, TOLERANCE),
        "{context}: {actual} is not {expected}"
    );
}
