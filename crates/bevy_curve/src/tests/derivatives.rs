//! Derivatives through all adaptors, compared with numeric differentiation.

use super::{assert_close, check_derivatives, ivl, numeric_derivatives};
use crate::{
    derivatives::{
        CurveWithDerivative, CurveWithTwoDerivatives, SampleDerivative, SampleTwoDerivatives,
    },
    ConstantCurve, CubicSegment, Curve, CurveExt, LinearReparamCurve,
};
use bevy_math::{
    common_traits::{Sum, WithDerivative, WithTwoDerivatives},
    vec2, Vec2,
};

type Wave = LinearReparamCurve<Vec2, CubicSegment<Vec2>>;

/// A cubic without symmetry, over the given domain.
fn wave(start: f32, end: f32) -> Wave {
    let coeff = [
        vec2(1.0, -2.0),
        vec2(3.0, 1.0),
        vec2(-4.0, 5.0),
        vec2(2.0, -3.5),
    ];
    CubicSegment { coeff }
        .reparametrize_linear(ivl(start, end))
        .unwrap()
}

fn first(jet: WithDerivative<Vec2>) -> [Vec2; 2] {
    [jet.value, jet.derivative]
}

fn second(jet: WithTwoDerivatives<Vec2>) -> [Vec2; 3] {
    [jet.value, jet.derivative, jet.second_derivative]
}

#[test]
fn constant_curves_stand_still() {
    let curve = ConstantCurve::new(ivl(1.0, 3.0), vec2(4.0, -5.0));
    let jet = curve.sample_with_two_derivatives(2.0).unwrap();
    assert_eq!(jet.value, vec2(4.0, -5.0));
    assert_eq!(jet.derivative, Vec2::ZERO);
    assert_eq!(jet.second_derivative, Vec2::ZERO);
}

#[test]
fn reparametrized_curves_follow_the_chain_rule() {
    check_derivatives(&wave(2.0, 5.0), 3.0, "linear");

    let times = CubicSegment {
        coeff: [2.0, 0.5, 1.5, 0.75],
    };
    let curve = wave(2.0, 5.0).reparametrize_by_curve(times);
    check_derivatives(&curve, 0.6, "by a curve");
}

#[test]
fn both_parts_of_a_chain_have_derivatives() {
    let chain = wave(2.0, 5.0).chain(wave(-3.0, -1.0)).unwrap();
    check_derivatives(&chain, 3.0, "first");
    check_derivatives(&chain, 5.5, "second");

    let continued = wave(2.0, 5.0).chain_continue(wave(-3.0, -1.0)).unwrap();
    check_derivatives(&continued, 3.0, "first, continued");
    check_derivatives(&continued, 5.5, "second, continued");
}

#[test]
fn repeated_curves_have_the_same_derivatives_each_time() {
    let repeated = wave(2.0, 5.0).repeat(2).unwrap();
    check_derivatives(&repeated, 3.0, "first time");
    check_derivatives(&repeated, 9.5, "third time");
    check_derivatives(&wave(2.0, 5.0).forever().unwrap(), -2.5, "before");
}

#[test]
fn going_backward_turns_only_the_first_derivative() {
    let there_and_back = wave(2.0, 5.0).ping_pong().unwrap();
    check_derivatives(&there_and_back, 3.0, "there");
    check_derivatives(&there_and_back, 6.0, "back");
    check_derivatives(&wave(2.0, 5.0).reverse().unwrap(), 3.0, "reversed");
}

#[test]
fn tuples_have_a_derivative_for_each_part() {
    let (slow, fast) = (wave(2.0, 5.0), wave(2.5, 4.0));
    let t = 3.0;
    let expected_slow = numeric_derivatives(|t| slow.sample_unchecked(t), t);
    let expected_fast = numeric_derivatives(|t| fast.sample_unchecked(t), t);

    let zipped = slow.clone().zip(fast).unwrap();
    let jet = zipped.sample_with_two_derivatives(t).unwrap();
    assert_eq!(jet.value, zipped.sample(t).unwrap());
    let Sum(first, second) = jet.derivative;
    assert_close(first, expected_slow.0, 0.01, "first part");
    assert_close(second, expected_fast.0, 0.01, "second part");
    let Sum(first, second) = jet.second_derivative;
    assert_close(first, expected_slow.1, 0.01, "first part, twice");
    assert_close(second, expected_fast.1, 0.01, "second part, twice");

    let graph = slow.clone().graph();
    let jet = graph.sample_with_two_derivatives(t).unwrap();
    assert_eq!(jet.value, (t, slow.sample(t).unwrap()));
    // The derivative of t is 1, and that of 1 is 0.
    let Sum(time, value) = jet.derivative;
    assert_eq!(time, 1.0);
    assert_close(value, expected_slow.0, 0.01, "graph");
    let Sum(time, value) = jet.second_derivative;
    assert_eq!(time, 0.0);
    assert_close(value, expected_slow.1, 0.01, "graph, twice");
}

#[test]
fn derivatives_exist_only_inside_the_domain() {
    let curve = wave(2.0, 5.0);
    assert!(curve.sample_with_derivative(1.9).is_none());
    assert!(curve.sample_with_two_derivatives(5.1).is_none());
    let [value, derivative, second_derivative] =
        second(curve.sample_with_two_derivatives(5.0).unwrap());
    let clamped = first(curve.sample_with_derivative_clamped(9.0));
    assert_eq!(clamped, [value, derivative]);
    let clamped = second(curve.sample_with_two_derivatives_clamped(9.0));
    assert_eq!(clamped, [value, derivative, second_derivative]);
}

#[test]
fn wrapped_curves_sample_derivatives() {
    let curve = wave(2.0, 5.0);
    let start = second(curve.sample_with_two_derivatives_unchecked(2.0));
    let inside = second(curve.sample_with_two_derivatives_unchecked(3.0));
    assert_ne!(start, inside);

    let one = curve.clone().with_derivative();
    assert_eq!(one.domain(), ivl(2.0, 5.0));
    assert_eq!(first(one.sample(3.0).unwrap()), inside[..2]);
    assert_eq!(first(one.sample_unchecked(3.0)), inside[..2]);
    assert_eq!(first(one.sample_clamped(-7.0)), start[..2]);
    assert!(one.sample(1.0).is_none());

    let two = curve.with_two_derivatives();
    assert_eq!(two.domain(), ivl(2.0, 5.0));
    assert_eq!(second(two.sample(3.0).unwrap()), inside);
    assert_eq!(second(two.sample_unchecked(3.0)), inside);
    assert_eq!(second(two.sample_clamped(-7.0)), start);
    assert!(two.sample(1.0).is_none());
}
