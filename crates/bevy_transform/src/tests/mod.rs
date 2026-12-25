//! Tests of the crate's documentation, with expected values that follow from the math.

#[cfg(feature = "bevy-support")]
mod hierarchy;
#[cfg(feature = "bevy-support")]
mod propagation;
#[cfg(feature = "bevy_reflect")]
mod reflection;
mod rotations;
mod transforms;

use crate::components::Transform;
use bevy_math::{Quat, Vec3};
use core::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

/// More than what a few operations on numbers of around 10 lose, and far less than any mistake.
const TOLERANCE: f32 = 2e-5;

/// Turns X to Y and Y to -X.
const QUARTER_TURN: Quat = Quat::from_xyzw(0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2);

/// Turns X to Y, Y to Z and Z to X.
const CYCLE: Quat = Quat::from_xyzw(0.5, 0.5, 0.5, 0.5);

/// Every part of it differs from the others.
const SAMPLE: Transform = Transform {
    translation: Vec3::new(7.0, 11.0, 13.0),
    rotation: QUARTER_TURN,
    scale: Vec3::new(2.0, 3.0, 5.0),
};

#[track_caller]
fn assert_close(actual: impl Into<Vec3>, expected: impl Into<Vec3>, context: &str) {
    let (actual, expected) = (actual.into(), expected.into());
    assert!(
        actual.abs_diff_eq(expected, TOLERANCE),
        "{context}: {actual} is not {expected}"
    );
}

#[test]
fn the_constants_are_what_they_say() {
    assert!(QUARTER_TURN.abs_diff_eq(Quat::from_rotation_z(FRAC_PI_2), TOLERANCE));
    assert_close(
        CYCLE * Vec3::new(1.0, 2.0, 3.0),
        Vec3::new(3.0, 1.0, 2.0),
        "cycle",
    );
}
