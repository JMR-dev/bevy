//! Tests of the traits for vector spaces and for interpolation.

use super::{assert_close, TOLERANCE};
use crate::{
    DVec2, DVec3, DVec4, Dir2, Dir3, Dir3A, MismatchedUnitsError, NormedVectorSpace, Quat, Rot2,
    ScalarField, StableInterpolate, Sum, TryStableInterpolate, Vec2, Vec3, Vec3A, Vec4,
    VectorSpace,
};
use alloc::vec;
use approx::assert_abs_diff_eq;
use core::f32::consts::{FRAC_PI_2, FRAC_PI_6, LN_10};

/// Checks the norm, and the distance to a vector three times as long, which is twice the norm.
#[track_caller]
fn check_norm<V: NormedVectorSpace<Scalar: PartialEq>>(vector: V, norm: V::Scalar) {
    let two = V::Scalar::ONE + V::Scalar::ONE;
    let longer = vector + vector * two;
    assert_eq!(vector.norm(), norm);
    assert_eq!(vector.norm_squared(), norm * norm);
    assert_eq!(vector.distance(longer), norm * two);
    assert_eq!(vector.distance_squared(longer), norm * norm * two * two);
}

#[test]
fn norms_are_euclidean() {
    check_norm(-6.0_f32, 6.0);
    check_norm(Vec2::new(3.0, -4.0), 5.0);
    check_norm(Vec3::new(2.0, -3.0, 6.0), 7.0);
    check_norm(Vec3A::new(2.0, -3.0, 6.0), 7.0);
    check_norm(Vec4::new(1.0, -2.0, 4.0, 10.0), 11.0);
    check_norm(-6.0_f64, 6.0);
    check_norm(DVec2::new(3.0, -4.0), 5.0);
    check_norm(DVec3::new(2.0, -3.0, 6.0), 7.0);
    check_norm(DVec4::new(1.0, -2.0, 4.0, 10.0), 11.0);
}

#[test]
fn sums_calculate_with_both_parts() {
    let parts = |sum: Sum<Vec2, f32>| (sum.0, sum.1);
    let [left, right] = [Sum(Vec2::new(1.0, 2.0), 3.0), Sum(Vec2::new(8.0, 6.0), 4.0)];
    assert_eq!(parts(left + right), (Vec2::new(9.0, 8.0), 7.0));
    assert_eq!(parts(left - right), (Vec2::new(-7.0, -4.0), -1.0));
    assert_eq!(parts(-left), (Vec2::new(-1.0, -2.0), -3.0));
    assert_eq!(parts(left * 2.0), (Vec2::new(2.0, 4.0), 6.0));
    assert_eq!(parts(right / 2.0), (Vec2::new(4.0, 3.0), 2.0));
    assert_eq!(parts(Sum::default()), (Vec2::ZERO, 0.0));
    assert_eq!(parts(left.lerp(right, 0.5)), (Vec2::new(4.5, 4.0), 3.5));
    assert_eq!(4.0_f32.recip(), ScalarField::recip(4.0_f32));
    assert_eq!(ScalarField::recip(-0.5_f64), -2.0);
}

/// A third of a quarter turn is 30°. Interpolating the coordinates would lead to 26.6°.
#[test]
fn rotations_and_directions_interpolate_at_constant_speed() {
    let third = 1.0 / 3.0;
    let expected = Vec2::from_angle(FRAC_PI_6);
    let in_space = Vec3::new(expected.x, 0.0, expected.y);

    let rotation = Rot2::IDENTITY.interpolate_stable(&Rot2::FRAC_PI_2, third);
    assert_abs_diff_eq!(rotation, Rot2::radians(FRAC_PI_6), epsilon = TOLERANCE);
    let end = Quat::from_rotation_y(-FRAC_PI_2);
    let rotation = Quat::IDENTITY.interpolate_stable(&end, third);
    assert_close(rotation * Vec3::X, in_space, "Quat");

    let direction = Dir2::X.interpolate_stable(&Dir2::Y, third);
    assert_abs_diff_eq!(*direction, expected, epsilon = TOLERANCE);
    let direction = Dir3::X.interpolate_stable(&Dir3::Z, third);
    assert_close(direction, in_space, "Dir3");
    let direction = Dir3A::X.interpolate_stable(&Dir3A::Z, third);
    assert_close(*direction, in_space, "Dir3A");
}

#[test]
fn tuples_interpolate_each_part() {
    let [start, end] = [(1.0, Vec2::new(2.0, 8.0)), (5.0, Vec2::new(4.0, 0.0))];
    let middle = start.interpolate_stable(&end, 0.25);
    assert_eq!(middle, (2.0, Vec2::new(2.5, 6.0)));
}

/// At a rate of ln 10, a tenth of the distance is left after one second, whatever the framerate.
#[test]
fn nudges_do_not_depend_on_the_framerate() {
    let target = Vec3::new(2.0, 3.0, 5.0);
    for steps in [1_u8, 4, 60] {
        let mut position = Vec3::ZERO;
        let mut positions = vec![Vec3::ZERO];
        for _ in 0..steps {
            let delta = 1.0 / f32::from(steps);
            position.smooth_nudge(&target, LN_10, delta);
            let goal = vec![target];
            positions.try_smooth_nudge(&goal, LN_10, delta).unwrap();
        }
        assert_close(position, target * 0.9, "smooth_nudge");
        assert_close(positions[0], target * 0.9, "try_smooth_nudge");
    }
    let mut position = Vec3::ONE;
    position.smooth_nudge(&target, 0.0, 1.0);
    assert_eq!(position, Vec3::ONE);
    position.smooth_nudge(&target, f32::INFINITY, 0.1);
    assert_eq!(position, target);
}

/// Like `Val` in `bevy_ui`, with only what the trait requires.
#[derive(Clone, Debug, PartialEq)]
enum Length {
    Pixels(f32),
    Percent(f32),
}

impl TryStableInterpolate for Length {
    type Error = MismatchedUnitsError;

    fn try_interpolate_stable(&self, other: &Self, t: f32) -> Result<Self, Self::Error> {
        match (self, other) {
            (Self::Pixels(a), Self::Pixels(b)) => Ok(Self::Pixels(a.interpolate_stable(b, t))),
            (Self::Percent(a), Self::Percent(b)) => Ok(Self::Percent(a.interpolate_stable(b, t))),
            _ => Err(MismatchedUnitsError),
        }
    }
}

#[test]
fn a_failed_interpolation_changes_nothing() {
    let mut length = Length::Pixels(10.0);
    let target = Length::Pixels(20.0);
    length.try_interpolate_stable_assign(&target, 0.5).unwrap();
    assert_eq!(length, Length::Pixels(15.0));
    length
        .try_smooth_nudge(&target, f32::INFINITY, 1.0)
        .unwrap();
    assert_eq!(length, target);

    let other = Length::Percent(30.0);
    assert!(length.try_interpolate_stable_assign(&other, 0.5).is_err());
    assert!(length.try_smooth_nudge(&other, 1.0, 1.0).is_err());
    assert_eq!(length, target);
}
