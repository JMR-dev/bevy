//! Tests that compare curves with formulas, known points and numeric derivatives.

mod adaptors;
mod cores;
mod derivatives;
mod easing;
#[cfg(feature = "bevy_reflect")]
mod reflection;
mod splines;

use crate::{
    derivatives::{SampleDerivative, SampleTwoDerivatives},
    Interval,
};
use bevy_math::{NormedVectorSpace, Vec2, VectorSpace};
use core::fmt::Debug;

fn ivl(start: f32, end: f32) -> Interval {
    Interval::new(start, end).unwrap()
}

#[track_caller]
fn assert_close<V>(actual: V, expected: V, tolerance: f32, context: &str)
where
    V: NormedVectorSpace<Scalar = f32> + Debug,
{
    assert!(
        actual.distance(expected) <= tolerance,
        "{context}: {actual:?} is not {expected:?}"
    );
}

/// The first and second derivative of `f` at `t`, from five samples up to 1/8 away. The error
/// grows with the fifth and sixth derivative, so there is none for a cubic.
/// <https://en.wikipedia.org/wiki/Five-point_stencil>
fn numeric_derivatives<V: VectorSpace<Scalar = f32>>(f: impl Fn(f32) -> V, t: f32) -> (V, V) {
    const STEP: f32 = 1.0 / 16.0;
    let [a, b, c, d, e] = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|steps| f(t + steps * STEP));
    let first = ((d - b) * 8.0 - (e - a)) / (12.0 * STEP);
    let second = ((b + d) * 16.0 - (a + e) - c * 30.0) / (12.0 * STEP * STEP);
    (first, second)
}

/// Checks both kinds of derivatives of a curve against its own positions.
#[track_caller]
fn check_derivatives<C>(curve: &C, t: f32, context: &str)
where
    C: SampleDerivative<Vec2> + SampleTwoDerivatives<Vec2>,
{
    // Rounding errors of positions up to 10 add up to about 0.001.
    const TOLERANCE: f32 = 0.01;
    let value = curve.sample(t).unwrap();
    let (first, second) = numeric_derivatives(|t| curve.sample(t).unwrap(), t);

    let one = curve.sample_with_derivative(t).unwrap();
    assert_eq!(one.value, value, "{context}");
    assert_close(one.derivative, first, TOLERANCE, context);

    let two = curve.sample_with_two_derivatives(t).unwrap();
    assert_eq!(two.value, value, "{context}");
    assert_close(two.derivative, first, TOLERANCE, context);
    assert_close(two.second_derivative, second, TOLERANCE, context);
    assert!(
        second.length() > 0.1,
        "{context}: too straight to prove anything"
    );
}
