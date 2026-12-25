//! Splines, checked where their control points determine position, velocity and acceleration,
//! and against the recursive definition of B-splines.

use super::{assert_close, check_derivatives, ivl};
use crate::{
    CubicBSpline, CubicBezier, CubicBezierEasing, CubicCardinalSpline, CubicCurve, CubicGenerator,
    CubicHermite, CubicNurbs, CubicNurbsError, CubicSegment, Curve, CyclicCubicGenerator, Interval,
    LinearSpline, RationalCurve, RationalGenerator, RationalSegment,
};
use alloc::{string::ToString, vec::Vec};
use bevy_math::{ops, vec2, FloatPow, Vec2};
use core::fmt::Display;

const TOLERANCE: f32 = 1e-5;

const POINTS: [Vec2; 6] = [
    vec2(-1.0, -2.0),
    vec2(0.5, 1.0),
    vec2(1.0, 3.0),
    vec2(-2.0, 1.5),
    vec2(4.0, 0.0),
    vec2(2.5, -3.0),
];

/// Checks position and velocity where segment `index` starts and where the one before ends.
#[track_caller]
fn check_joint(curve: &CubicCurve<Vec2>, index: usize, position: Vec2, velocity: Vec2) {
    let segments = curve.segments();
    if let Some(next) = segments.get(index) {
        assert_close(next.position(0.0), position, TOLERANCE, "next segment");
        assert_close(next.velocity(0.0), velocity, TOLERANCE, "next velocity");
    }
    if let Some(last) = index.checked_sub(1).map(|last| segments[last]) {
        assert_close(last.position(1.0), position, TOLERANCE, "last segment");
        assert_close(last.velocity(1.0), velocity, TOLERANCE, "last velocity");
    }
}

/// Checks that a generator refuses its input, and says how many points it needs.
#[track_caller]
fn check_too_few<T, E: Display>(result: Result<T, E>, expected: usize, given: usize) {
    let message = result.err().unwrap().to_string();
    let numbers: Vec<usize> = message
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    assert_eq!(numbers, [expected, given], "{message}");
}

#[test]
fn hermite_splines_have_the_given_tangents() {
    let tangents = [vec2(1.0, 0.5), vec2(-2.0, 3.0), vec2(0.0, -4.0)];
    let spline = CubicHermite::new(POINTS, tangents);
    // What has no partner is left out.
    assert_eq!(spline.control_points.len(), 3);

    let open = spline.to_curve().unwrap();
    assert_eq!(open.segments().len(), 2);
    let closed = spline.to_curve_cyclic().unwrap();
    assert_eq!(closed.segments().len(), 3);
    for index in 0..3 {
        check_joint(&open, index, POINTS[index], tangents[index]);
        check_joint(&closed, index, POINTS[index], tangents[index]);
    }
    check_joint(&closed, 3, POINTS[0], tangents[0]);
}

#[test]
fn closed_cardinal_splines_take_tangents_from_both_neighbors() {
    let spline = CubicCardinalSpline::new(0.3, POINTS);
    let closed = spline.to_curve_cyclic().unwrap();
    assert_eq!(closed.segments().len(), 6);
    for index in 0..=6 {
        let tangent = (POINTS[(index + 1) % 6] - POINTS[(index + 5) % 6]) * 0.3;
        check_joint(&closed, index, POINTS[index % 6], tangent);
    }
    assert_eq!(CubicCardinalSpline::new_catmull_rom(POINTS).tension, 0.5);

    // With two points, both neighbors are the same one, so the tangents vanish.
    let back_and_forth = CubicCardinalSpline::new(0.3, [POINTS[0], POINTS[1]]);
    let curve = back_and_forth.to_curve_cyclic().unwrap();
    assert_eq!(curve.segments().len(), 2);
    for index in 0..=2 {
        check_joint(&curve, index, POINTS[index % 2], Vec2::ZERO);
    }
}

/// A uniform B-spline is at `(a + 4b + c) / 6` at its joints, with a velocity of `(c - a) / 2`
/// and an acceleration of `a - 2b + c`.
/// <https://web.mit.edu/hyperbook/Patrikalakis-Maekawa-Cho/node17.html>
#[test]
fn b_splines_are_smooth_at_their_joints() {
    let spline = CubicBSpline::new(POINTS);
    let open = spline.to_curve().unwrap();
    let closed = spline.to_curve_cyclic().unwrap();
    for (curve, segments) in [(open, 3), (closed, 6)] {
        assert_eq!(curve.segments().len(), segments);
        for index in 0..=segments {
            let [a, b, c] = [0, 1, 2].map(|offset| POINTS[(index + offset) % 6]);
            check_joint(&curve, index, (a + b * 4.0 + c) / 6.0, (c - a) / 2.0);
            let acceleration = curve.acceleration(index as f32);
            assert_close(acceleration, a - b * 2.0 + c, TOLERANCE, "acceleration");
        }
    }
}

#[test]
fn linear_splines_connect_the_points() {
    let spline = LinearSpline::new(POINTS);
    let open = spline.to_curve().unwrap();
    assert_eq!(open.domain(), ivl(0.0, 5.0));
    let closed = spline.to_curve_cyclic().unwrap();
    assert_eq!(closed.domain(), ivl(0.0, 6.0));
    for index in 0..6 {
        let (from, to) = (POINTS[index], POINTS[(index + 1) % 6]);
        let t = index as f32 + 0.25;
        let expected = from * 0.75 + to * 0.25;
        assert_close(closed.position(t), expected, TOLERANCE, "closed");
        assert_close(closed.velocity(t), to - from, TOLERANCE, "velocity");
        if index < 5 {
            assert_close(open.position(t), expected, TOLERANCE, "open");
        }
    }
}

#[test]
fn splines_say_how_many_points_they_need() {
    let none: [Vec2; 0] = [];
    let one = [POINTS[0]];
    check_too_few(CubicHermite::new(one, one).to_curve(), 2, 1);
    check_too_few(CubicHermite::new(none, none).to_curve_cyclic(), 2, 0);
    check_too_few(CubicCardinalSpline::new(0.5, one).to_curve(), 2, 1);
    check_too_few(CubicCardinalSpline::new(0.5, one).to_curve_cyclic(), 2, 1);
    check_too_few(CubicBSpline::new([POINTS[0]; 3]).to_curve(), 4, 3);
    check_too_few(CubicBSpline::new(none).to_curve_cyclic(), 2, 0);
    check_too_few(LinearSpline::new(one).to_curve(), 2, 1);
    check_too_few(LinearSpline::new(none).to_curve_cyclic(), 2, 0);
    assert!(CubicBezier::<Vec2>::new([]).to_curve().is_err());

    // The points are public, so they can go missing after the check in the constructor.
    let mut nurbs = CubicNurbs::new(POINTS, None::<[f32; 6]>, None::<[f32; 10]>).unwrap();
    nurbs.control_points.truncate(3);
    check_too_few(nurbs.to_curve(), 4, 3);
}

/// How much control point `index` counts at `t`, by the Cox-de Boor recursion. It calls itself
/// at most `degree` levels deep.
/// <https://en.wikipedia.org/wiki/De_Boor%27s_algorithm>
fn basis(knots: &[f32], index: usize, degree: usize, t: f32) -> f32 {
    if degree == 0 {
        return f32::from(knots[index] <= t && t < knots[index + 1]);
    }
    let share = |part: f32, whole: f32| if whole == 0.0 { 0.0 } else { part / whole };
    let (start, end) = (knots[index], knots[index + degree]);
    let (next_start, next_end) = (knots[index + 1], knots[index + degree + 1]);
    share(t - start, end - start) * basis(knots, index, degree - 1, t)
        + share(next_end - t, next_end - next_start) * basis(knots, index + 1, degree - 1, t)
}

const WEIGHTS: [f32; 6] = [1.0, 2.0, 0.5, 1.5, 0.75, 1.25];

/// Not evenly spaced, and with a length of 18, which becomes 3 for the three segments.
const KNOTS: [f32; 10] = [1.0, 2.0, 3.0, 5.0, 8.0, 12.0, 15.0, 17.0, 18.0, 19.0];

fn uneven_nurbs() -> RationalCurve<Vec2> {
    CubicNurbs::new(POINTS, Some(WEIGHTS), Some(KNOTS))
        .unwrap()
        .to_curve()
        .unwrap()
}

/// Checks a curve against the definition of NURBS, for knots that need no scaling.
#[track_caller]
fn check_nurbs(curve: &RationalCurve<Vec2>, weights: [f32; 6], knots: [f32; 10]) {
    // The curve starts at the fourth knot and ends at the fourth last.
    assert_close(curve.length(), knots[6] - knots[3], TOLERANCE, "length");
    for step in 0..20 {
        let t = curve.length() * step as f32 / 20.0;
        let mut point = Vec2::ZERO;
        let mut total = 0.0;
        for index in 0..6 {
            let share = basis(&knots, index, 3, knots[3] + t) * weights[index];
            point += POINTS[index] * share;
            total += share;
        }
        assert_close(curve.position(t), point / total, 1e-4, "position");
    }
}

#[test]
fn nurbs_match_the_recursive_definition() {
    let scaled = KNOTS.map(|knot| (knot - 1.0) / 6.0);
    check_nurbs(&uneven_nurbs(), WEIGHTS, scaled);

    // A double knot leaves out a segment.
    let double = [0.0, 0.0, 0.0, 0.0, 1.5, 1.5, 3.0, 3.0, 3.0, 3.0];
    let curve = CubicNurbs::new(POINTS, Some(WEIGHTS), Some(double)).unwrap();
    let curve = curve.to_curve().unwrap();
    assert_eq!(curve.segments().len(), 2);
    check_nurbs(&curve, WEIGHTS, double);
}

#[test]
fn default_nurbs_run_from_the_first_to_the_last_point() {
    let nurbs = CubicNurbs::new(POINTS, None::<[f32; 6]>, None::<[f32; 10]>).unwrap();
    let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0, 3.0];
    assert_eq!(nurbs.knots, knots);
    let curve = nurbs.to_curve().unwrap();
    check_nurbs(&curve, [1.0; 6], knots);
    assert_eq!(curve.domain(), ivl(0.0, 3.0));
    assert_close(curve.position(-1.0), POINTS[0], TOLERANCE, "start");
    assert_close(curve.position(9.0), POINTS[5], TOLERANCE, "end");
    assert_eq!(CubicNurbs::<Vec2>::open_uniform_knots(3), None);
}

#[test]
fn uniform_nurbs_are_b_splines() {
    let knots = CubicNurbs::<Vec2>::uniform_knots(6).unwrap();
    assert_eq!(knots.len(), 10);
    assert_eq!(CubicNurbs::<Vec2>::uniform_knots(3), None);
    let nurbs = CubicNurbs::new(POINTS, None::<[f32; 6]>, Some(knots)).unwrap();
    let nurbs = nurbs.to_curve().unwrap();
    let spline = CubicBSpline::new(POINTS).to_curve().unwrap();
    // Both have three segments. Those of the NURBS are shorter, but have the same shape.
    for (rational, cubic) in nurbs.segments().iter().zip(spline.segments()) {
        for t in [0.0, 0.3, 0.8, 1.0] {
            assert_close(rational.position(t), cubic.position(t), TOLERANCE, "shape");
        }
    }
}

#[test]
fn nurbs_refuse_bad_parameters() {
    use CubicNurbsError::*;
    let new = |points: usize, weights: &[f32], knots: &[f32]| {
        CubicNurbs::new(
            POINTS.into_iter().take(points),
            Some(weights.iter().copied()),
            Some(knots.iter().copied()),
        )
        .err()
    };
    assert!(matches!(
        new(3, &WEIGHTS, &KNOTS),
        Some(NotEnoughControlPoints { provided: 3 })
    ));
    assert!(matches!(
        new(6, &WEIGHTS, &KNOTS[1..]),
        Some(KnotsNumberMismatch {
            expected: 10,
            provided: 9
        })
    ));
    assert!(matches!(
        new(6, &WEIGHTS[2..], &KNOTS),
        Some(WeightsNumberMismatch {
            expected: 6,
            provided: 4
        })
    ));
    let mut descending = KNOTS;
    descending.swap(4, 5);
    assert!(matches!(
        new(6, &WEIGHTS, &descending),
        Some(DescendingKnots)
    ));
    assert!(matches!(new(6, &WEIGHTS, &[2.0; 10]), Some(ConstantKnots)));
}

#[test]
fn splines_have_derivatives() {
    let cubic = CubicBSpline::new(POINTS).to_curve().unwrap();
    check_derivatives(&cubic, 1.5, "curve");
    check_derivatives(&cubic.segments()[0], 0.3, "segment");

    let rational = uneven_nurbs();
    let segment = &rational.segments()[0];
    assert_eq!(segment.domain(), Interval::UNIT);
    check_derivatives(segment, 0.6, "rational segment");
}

#[test]
fn derivatives_of_nurbs_respect_the_length_of_segments() {
    // In the middle of the three segments, which are 1/2, 2/3 and 1/2 long.
    let curve = uneven_nurbs();
    for t in [0.25, 0.8, 1.4] {
        check_derivatives(&curve, t, "uneven knots");
    }
}

/// Bernstein's formula for a Bézier curve, and its first two derivatives.
fn bernstein([a, b, c, d]: [Vec2; 4], t: f32) -> [Vec2; 3] {
    let s = 1.0 - t;
    [
        a * s.cubed() + b * 3.0 * s.squared() * t + c * 3.0 * s * t.squared() + d * t.cubed(),
        ((b - a) * s.squared() + (c - b) * 2.0 * s * t + (d - c) * t.squared()) * 3.0,
        ((c - b * 2.0 + a) * s + (d - c * 2.0 + b) * t) * 6.0,
    ]
}

#[test]
fn curves_are_split_evenly() {
    let points = [POINTS[0], POINTS[1], POINTS[2], POINTS[3]];
    let segment = CubicSegment::new_bezier(points);
    let expected = [0.0, 0.25, 0.5, 0.75, 1.0].map(|t| bernstein(points, t));
    let check = |samples: Vec<Vec2>, order: usize| {
        assert_eq!(samples.len(), expected.len());
        for (actual, expected) in samples.into_iter().zip(expected) {
            assert_close(actual, expected[order], TOLERANCE, "sample");
        }
    };
    check(segment.iter_positions(4).collect(), 0);
    check(segment.iter_velocities(4).collect(), 1);
    check(segment.iter_accelerations(4).collect(), 2);
    assert_eq!(segment.domain(), Interval::UNIT);
}

#[test]
fn curves_grow_by_segments() {
    let [a, b, c] = [0.0, 1.0, 2.0].map(|x| CubicSegment {
        coeff: [vec2(x, 5.0), vec2(1.0, x), Vec2::ZERO, Vec2::ZERO],
    });
    assert_eq!(CubicCurve::<Vec2>::from_segments([]), None);
    let mut curve = CubicCurve::from_segments([a]).unwrap();
    curve.push_segment(b);
    curve.extend([c]);
    assert_eq!(curve.segments(), [a, b, c]);
    assert_eq!(curve.domain(), ivl(0.0, 3.0));
    assert_eq!(curve.position(2.5), vec2(2.5, 6.0));

    let [a, b, c] = [(a, 1.0), (b, 2.0), (c, 0.5)].map(|(segment, knot_span)| RationalSegment {
        knot_span,
        ..segment.into()
    });
    assert_eq!(RationalCurve::<Vec2>::from_segments([]), None);
    let mut rational = RationalCurve::from_segments([a]).unwrap();
    rational.push_segment(b);
    rational.extend([c]);
    assert_eq!(rational.segments(), [a, b, c]);
    assert_eq!(rational.domain(), ivl(0.0, 3.5));
    // Half of the last segment, which starts at 3.
    assert_eq!(rational.sample(3.25), Some(vec2(2.5, 6.0)));
    assert_eq!(rational.into_iter().collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(curve.into_iter().count(), 3);
}

/// The keywords as in <https://www.w3.org/TR/css-easing-1/#cubic-bezier-easing-functions>.
#[test]
fn css_keywords_have_their_published_curves() {
    let css = [
        (CubicBezierEasing::EASE, [0.25, 0.1, 0.25, 1.0]),
        (CubicBezierEasing::EASE_IN, [0.42, 0.0, 1.0, 1.0]),
        (CubicBezierEasing::EASE_OUT, [0.0, 0.0, 0.58, 1.0]),
        (CubicBezierEasing::EASE_IN_OUT, [0.42, 0.0, 0.58, 1.0]),
    ];
    for (easing, [x1, y1, x2, y2]) in css {
        let points = [Vec2::ZERO, vec2(x1, y1), vec2(x2, y2), Vec2::ONE];
        assert_eq!(easing.control_points(), points);
        for step in 0..=16 {
            let [on_curve, ..] = bernstein(points, step as f32 / 16.0);
            let eased = easing.ease(on_curve.x);
            assert!(ops::abs(eased - on_curve.y) < 1e-4, "{easing:?} {eased}");
        }
    }
    assert_eq!(CubicBezierEasing::default(), CubicBezierEasing::EASE);
    let segment = CubicSegment::from(CubicBezierEasing::EASE_IN);
    assert_eq!(
        segment,
        CubicSegment::new_bezier(CubicBezierEasing::EASE_IN.control_points())
    );
}

/// With `x = t³`, the curve starts so steeply that Newton's method needs help.
#[test]
fn steep_easings_are_solved_too() {
    let easing = CubicBezierEasing::new((0.0, 0.5), (0.0, 1.0));
    for x in [5e-5, 5e-4, 0.3] {
        let t = ops::cbrt(x);
        let [on_curve, ..] = bernstein(easing.control_points(), t);
        // An error of 1e-5 in x is one of 1e-5 / 3t² in t, and y grows 1.5 times as fast.
        let tolerance = 6e-6 / (t * t);
        let eased = easing.ease(x);
        assert!(ops::abs(eased - on_curve.y) < tolerance, "{x}: {eased}");
    }
}
