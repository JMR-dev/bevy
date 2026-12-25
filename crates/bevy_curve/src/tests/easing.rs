//! Easing functions against the formulas in their documentation, and easing between values
//! against the geometry of rotations.

use super::assert_close;
use crate::{Curve, Ease, EaseFunction, EasingCurve};
use bevy_math::{ops, Dir2, Dir3, Dir3A, Quat, Rot2, StableInterpolate, Vec2, Vec3, Vec4};
use core::f32::consts::{FRAC_PI_2, PI};
use EaseFunction::*;

const TOLERANCE: f32 = 2e-6;

/// Times on both sides of every place where a function changes its formula.
const TIMES: [f32; 9] = [0.0, 0.07, 0.2, 0.41, 0.5, 0.63, 0.8, 0.94, 1.0];

#[track_caller]
fn check_formula(function: EaseFunction, formula: impl Fn(f32) -> f32) {
    use alloc::format;
    for t in TIMES {
        let context = format!("{function:?} at {t}");
        assert_close(function.sample(t).unwrap(), formula(t), TOLERANCE, &context);
    }
}

#[test]
fn powers_follow_their_formulas() {
    let power = |exponent: f32| move |t| ops::powf(t, exponent);
    check_formula(QuadraticIn, power(2.0));
    check_formula(CubicIn, power(3.0));
    check_formula(QuarticIn, power(4.0));
    check_formula(QuinticIn, power(5.0));
    let mirrored = |exponent: f32| move |t| 1.0 - ops::powf(1.0 - t, exponent);
    check_formula(QuadraticOut, mirrored(2.0));
    check_formula(CubicOut, mirrored(3.0));
    check_formula(QuarticOut, mirrored(4.0));
    check_formula(QuinticOut, mirrored(5.0));
}

#[test]
fn smooth_steps_are_halves_of_a_whole() {
    let smooth = |t: f32| 3.0 * t * t - 2.0 * t * t * t;
    check_formula(SmoothStep, smooth);
    check_formula(SmoothStepIn, |t| 2.0 * smooth(t / 2.0));
    check_formula(SmoothStepOut, |t| 2.0 * smooth(0.5 + t / 2.0) - 1.0);

    let smoother = |t: f32| t * t * t * (6.0 * t * t - 15.0 * t + 10.0);
    check_formula(SmootherStep, smoother);
    check_formula(SmootherStepIn, |t| 2.0 * smoother(t / 2.0));
    check_formula(SmootherStepOut, |t| 2.0 * smoother(0.5 + t / 2.0) - 1.0);
}

#[test]
fn circles_waves_and_exponentials_follow_their_formulas() {
    check_formula(SineIn, |t| 1.0 - ops::cos(t * FRAC_PI_2));
    check_formula(SineOut, |t| ops::sin(t * FRAC_PI_2));
    // Points on circles with radius 1 around (0, 1) and (1, 0).
    check_formula(CircularIn, |t| 1.0 - ops::sin(ops::acos(t)));
    check_formula(CircularOut, |t| ops::sin(ops::acos(1.0 - t)));
    let exponential = |t: f32| (ops::exp2(10.0 * t) - 1.0) / 1023.0;
    check_formula(ExponentialIn, exponential);
    check_formula(ExponentialOut, |t| 1.0 - exponential(1.0 - t));
}

#[test]
fn elastic_functions_follow_their_formulas() {
    let third = 2.0 * PI / 3.0;
    check_formula(ElasticIn, |t| {
        -ops::exp2(10.0 * t - 10.0) * ops::sin((10.0 * t - 10.75) * third)
    });
    check_formula(ElasticOut, |t| {
        ops::exp2(-10.0 * t) * ops::sin((10.0 * t - 0.75) * third) + 1.0
    });
    // https://easings.net/#easeInOutElastic
    check_formula(ElasticInOut, |t| {
        let wave = ops::sin((20.0 * t - 11.125) * 2.0 * PI / 4.5) / 2.0;
        if t < 0.5 {
            -ops::exp2(20.0 * t - 10.0) * wave
        } else {
            ops::exp2(10.0 - 20.0 * t) * wave + 1.0
        }
    });

    for omega in [4.0, 25.0] {
        check_formula(Elastic(omega), |t| {
            let (sin, cos) = ops::sin_cos(omega * t);
            1.0 - (1.0 - t) * (1.0 - t) * (2.0 * sin / omega + cos)
        });
    }
}

#[test]
fn back_functions_overshoot() {
    let back = |t: f32| 2.70158 * t * t * t - 1.70158 * t * t;
    check_formula(BackIn, back);
    check_formula(BackOut, |t| 1.0 - back(1.0 - t));

    // Code and documentation disagree about the third one. Halves of the two above, as documented,
    // would have the factor 1.70158, and https://easings.net/#easeInOutBack has 1.70158 * 1.525.
    // The code adds the two numbers. This only records that, so that a change gets noticed.
    let factor = 1.70158 + 1.525;
    let steeper = |t: f32| (factor + 1.0) * t * t * t - factor * t * t;
    check_formula(BackInOut, |t| {
        if t < 0.5 {
            steeper(2.0 * t) / 2.0
        } else {
            1.0 - steeper(2.0 - 2.0 * t) / 2.0
        }
    });
}

/// A ball that loses 70% of its height each time it touches the ground, which is at 1.
#[test]
fn bounces_are_parabolas_of_shrinking_height() {
    let ball = |t: f32| {
        let (top, half_width, height) = match t {
            ..0.3636 => (0.0, 4.0 / 11.0, 1.0),
            ..0.7272 => (6.0 / 11.0, 2.0 / 11.0, 0.3),
            ..0.9 => (179.0 / 220.0, 19.0 / 220.0, 0.09),
            _ => (0.95, 0.05, 0.027),
        };
        let from_top = (t - top) / half_width;
        1.0 - height * (1.0 - from_top * from_top)
    };
    check_formula(BounceOut, ball);
    check_formula(BounceIn, |t| 1.0 - ball(1.0 - t));
    check_formula(BounceInOut, |t| {
        if t < 0.5 {
            0.5 - ball(1.0 - 2.0 * t) / 2.0
        } else {
            0.5 + ball(2.0 * t - 1.0) / 2.0
        }
    });
}

/// Checks that easing starts at `start` and turns by the same angle in the same time, also
/// before the start and after the end, which is 30° away.
#[track_caller]
fn check_turning<T: Ease + Copy>(start: T, end: T, angle_between: impl Fn(T, T) -> f32) {
    let curve = T::interpolating_curve_unbounded(start, end);
    for (t, from_start, from_end) in [
        (-1.0, 30.0, 60.0),
        (0.0, 0.0, 30.0),
        (0.4, 12.0, 18.0),
        (1.0, 30.0, 0.0),
        (3.0, 90.0, 60.0),
    ] {
        let value = curve.sample(t).unwrap();
        // The angle comes from a cosine that is flat near 0, where rounding shifts it by about
        // `sqrt(f32::EPSILON)`, or 0.02 degrees.
        let (actual_start, actual_end) = (angle_between(start, value), angle_between(end, value));
        assert_close(actual_start.to_degrees(), from_start, 0.05, "from start");
        assert_close(actual_end.to_degrees(), from_end, 0.05, "from end");
    }
}

#[test]
fn directions_turn_at_constant_speed() {
    let turn = Rot2::degrees(30.0);
    let start = Dir2::from_xy(3.0, 4.0).unwrap();
    check_turning(start, turn * start, |a, b| {
        a.rotation_to(b).as_radians().abs()
    });

    let start = Dir3::from_xyz(2.0, -3.0, 6.0).unwrap();
    let axis = start.any_orthonormal_vector();
    let turn = Quat::from_axis_angle(axis, 30_f32.to_radians());
    check_turning(start, turn * start, |a, b| a.angle_between(*b));
    let start = Dir3A::from(start);
    check_turning(start, turn * start, |a, b| a.angle_between(*b));
}

#[test]
fn rotations_take_the_shorter_way() {
    let start = Quat::from_rotation_x(0.4);
    let end = Quat::from_rotation_x(1.2);
    // Both signs stand for the same rotation.
    for end in [end, -end] {
        let half = Quat::interpolating_curve_unbounded(start, end)
            .sample(0.5)
            .unwrap();
        let expected = Quat::from_rotation_x(0.8);
        assert!(half.angle_between(expected) < 1e-3, "{half}");
    }
    let start = Rot2::degrees(170.0);
    let curve = EasingCurve::new(start, Rot2::degrees(-150.0), Linear);
    let quarter = curve.sample(0.25).unwrap();
    assert!(quarter.angle_to(Rot2::PI).abs() < 1e-5, "{quarter:?}");
}

#[test]
fn each_part_of_a_tuple_is_eased_on_its_own() {
    let start = (1.0, Vec2::new(2.0, 3.0), Vec3::new(4.0, 5.0, 6.0));
    let end = (3.0, Vec2::new(6.0, -1.0), Vec3::new(4.0, 13.0, 2.0));
    let curve = EasingCurve::new(start, end, QuadraticIn);
    // At half time, a quarter of the way is done.
    let expected = (1.5, Vec2::new(3.0, 2.0), Vec3::new(4.0, 7.0, 5.0));
    assert_eq!(curve.sample(0.5), Some(expected));

    let start = (1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0);
    let end = (2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0);
    let tripled = (
        3.0, 6.0, 9.0, 12.0, 15.0, 18.0, 21.0, 24.0, 27.0, 30.0, 33.0,
    );
    let curve = Ease::interpolating_curve_unbounded(start, end);
    assert_eq!(curve.sample(2.0), Some(tripled));
}

#[test]
fn vectors_are_eased_like_they_are_interpolated() {
    let (start, end) = (
        Vec4::new(1.0, 2.0, 3.0, 4.0),
        Vec4::new(9.0, 6.0, -5.0, 0.0),
    );
    let curve = EasingCurve::new(start, end, SmoothStep);
    // 3 * 0.25² - 2 * 0.25³
    let expected = start.interpolate_stable(&end, 0.15625);
    assert_eq!(curve.sample(0.25), Some(expected));
}
