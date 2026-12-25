//! Adaptors, checked on `t²` and `3t + 1` over domains that start at different times.

use super::ivl;
use crate::{
    iterable::IterableCurve, ChainError, ConstantCurve, Curve, CurveExt, CurveResampleExt,
    FunctionCurve, Interval, LinearReparamError, PingPongError, RepeatError, ResamplingError,
    ReverseError,
};
use alloc::{vec, vec::Vec};
use bevy_math::VectorSpace;

type Function = FunctionCurve<f32, fn(f32) -> f32>;

fn square(start: f32, end: f32) -> Function {
    FunctionCurve::new(ivl(start, end), |t| t * t)
}

fn line(start: f32, end: f32) -> Function {
    FunctionCurve::new(ivl(start, end), |t| 3.0 * t + 1.0)
}

const INF: f32 = f32::INFINITY;

#[test]
fn linear_reparametrization_stretches_the_domain() {
    let curve = square(2.0, 6.0)
        .reparametrize_linear(ivl(10.0, 12.0))
        .unwrap();
    assert_eq!(curve.domain(), ivl(10.0, 12.0));
    // A quarter of the way from 2 to 6 is 3.
    let samples: Vec<_> = curve.sample_iter([9.9, 10.0, 10.5, 12.0, 12.1]).collect();
    assert_eq!(samples, [None, Some(4.0), Some(9.0), Some(36.0), None]);

    assert!(matches!(
        square(2.0, INF).reparametrize_linear(Interval::UNIT),
        Err(LinearReparamError::SourceCurveUnbounded)
    ));
    assert!(matches!(
        square(2.0, 6.0).reparametrize_linear(ivl(-INF, 0.0)),
        Err(LinearReparamError::TargetIntervalUnbounded)
    ));
}

#[test]
fn a_curve_can_provide_the_sample_times() {
    let curve = square(0.0, 20.0).reparametrize_by_curve(line(1.0, 2.0));
    assert_eq!(curve.domain(), ivl(1.0, 2.0));
    // (3 * 1.5 + 1)²
    assert_eq!(curve.sample(1.5), Some(30.25));
    assert_eq!(curve.sample(2.5), None);
}

#[test]
fn graphs_and_pairs_keep_their_order() {
    let graph = square(1.0, 4.0).graph();
    assert_eq!(graph.domain(), ivl(1.0, 4.0));
    assert_eq!(graph.sample(3.0), Some((3.0, 9.0)));

    let pair = square(0.0, 4.0).zip(line(1.0, 6.0)).unwrap();
    assert_eq!(pair.domain(), ivl(1.0, 4.0));
    assert_eq!(pair.sample(3.0), Some((9.0, 10.0)));
    assert_eq!(pair.sample(0.5), None);
    let flipped = pair.flip();
    assert_eq!(flipped.domain(), ivl(1.0, 4.0));
    assert_eq!(flipped.sample(3.0), Some((10.0, 9.0)));

    // Domains that only share an end point have no interior in common.
    assert!(square(0.0, 1.0).zip(line(1.0, 2.0)).is_err());
}

#[test]
fn chained_curves_start_where_the_first_ends() {
    let curve = square(1.0, 3.0).chain(line(5.0, 7.0)).unwrap();
    assert_eq!(curve.domain(), ivl(1.0, 5.0));
    let samples: Vec<_> = curve.sample_iter([1.5, 3.0, 3.5, 5.0, 5.5]).collect();
    assert_eq!(
        samples,
        [Some(2.25), Some(9.0), Some(17.5), Some(22.0), None]
    );

    let endless = square(-INF, 3.0).chain(line(5.0, INF)).unwrap();
    assert_eq!(endless.domain(), Interval::EVERYWHERE);
    assert_eq!(endless.sample(13.0), Some(46.0));

    assert!(matches!(
        square(1.0, INF).chain(line(5.0, 7.0)),
        Err(ChainError::FirstEndInfinite)
    ));
    assert!(matches!(
        square(1.0, 3.0).chain(line(-INF, 7.0)),
        Err(ChainError::SecondStartInfinite)
    ));
}

#[test]
fn continued_curves_need_finite_ends() {
    assert!(matches!(
        square(1.0, INF).chain_continue(line(5.0, 7.0)),
        Err(ChainError::FirstEndInfinite)
    ));
    assert!(matches!(
        square(1.0, 3.0).chain_continue(line(-INF, 7.0)),
        Err(ChainError::SecondStartInfinite)
    ));
}

#[test]
fn continued_curves_make_no_jump() {
    // The second curve starts at 5, so its first value of 16 moves to 9, and everything with it.
    let curve = square(1.0, 3.0).chain_continue(line(5.0, 7.0)).unwrap();
    assert_eq!(curve.domain(), ivl(1.0, 5.0));
    let samples: Vec<_> = curve.sample_iter([1.5, 3.0, 3.5, 5.0]).collect();
    assert_eq!(samples, [Some(2.25), Some(9.0), Some(10.5), Some(15.0)]);

    let endless = square(-INF, 3.0).chain_continue(line(5.0, INF)).unwrap();
    assert_eq!(endless.sample(4.0), Some(12.0));
}

#[test]
fn repetitions_start_over_at_the_start_of_the_domain() {
    let curve = square(1.0, 3.0).repeat(2).unwrap();
    assert_eq!(curve.domain(), ivl(1.0, 7.0));
    let samples: Vec<_> = curve.sample_iter([1.0, 3.0, 3.5, 7.0, 7.5]).collect();
    assert_eq!(samples, [Some(1.0), Some(9.0), Some(2.25), Some(9.0), None]);
    assert_eq!(square(1.0, 3.0).repeat(0).unwrap().domain(), ivl(1.0, 3.0));

    let forever = square(1.0, 3.0).forever().unwrap();
    assert_eq!(forever.domain(), Interval::EVERYWHERE);
    assert_eq!(forever.sample(-0.5), Some(2.25));
}

#[test]
fn unbounded_curves_cannot_be_turned_around_or_repeated() {
    assert!(matches!(
        square(-INF, 3.0).reverse(),
        Err(ReverseError::SourceDomainEndInfinite)
    ));
    assert!(matches!(
        square(1.0, INF).repeat(2),
        Err(RepeatError::SourceDomainUnbounded)
    ));
    assert!(matches!(
        square(-INF, 3.0).forever(),
        Err(RepeatError::SourceDomainUnbounded)
    ));
    assert!(matches!(
        square(1.0, INF).ping_pong(),
        Err(PingPongError::SourceDomainEndInfinite)
    ));
    // There and back again only needs an end to turn around at.
    let there_and_back = square(-INF, 3.0).ping_pong().unwrap();
    assert_eq!(there_and_back.domain(), Interval::EVERYWHERE);
    assert_eq!(there_and_back.sample(5.0), Some(1.0));
}

#[test]
fn resampling_interpolates_between_the_samples() {
    let lerp = |x: &f32, y: &f32, t: f32| x.lerp(*y, t);
    // The samples are 1, 4 and 9.
    let curve = square(1.0, 3.0).resample(2, lerp).unwrap();
    assert_eq!(curve.domain(), ivl(1.0, 3.0));
    let samples: Vec<_> = curve.sample_iter([1.5, 2.0, 2.5, 3.5]).collect();
    assert_eq!(samples, [Some(2.5), Some(4.0), Some(6.5), None]);
    assert_eq!(curve.sample_clamped(3.5), 9.0);

    // Only 1, 1.5 and 3 are left of the times, with the samples 1, 2.25 and 9.
    let times = [3.0, 1.0, f32::NAN, 1.0, 1.5, 8.0, INF];
    let curve = square(1.0, 3.0).resample_uneven(times, lerp).unwrap();
    assert_eq!(curve.domain(), ivl(1.0, 3.0));
    let samples: Vec<_> = curve.sample_iter([1.25, 1.5, 2.25, 3.5]).collect();
    assert_eq!(samples, [Some(1.625), Some(2.25), Some(5.625), None]);
    assert_eq!(curve.sample_clamped(0.0), 1.0);
}

#[test]
fn resampling_needs_two_samples_and_a_bounded_domain() {
    let lerp = |x: &f32, y: &f32, t: f32| x.lerp(*y, t);
    assert!(matches!(
        square(1.0, 3.0).resample(0, lerp),
        Err(ResamplingError::NotEnoughSamples(1))
    ));
    assert!(matches!(
        square(1.0, INF).resample(5, lerp),
        Err(ResamplingError::UnboundedDomain)
    ));
    assert!(matches!(
        square(1.0, 3.0).resample_uneven([2.0, 2.0, 7.0], lerp),
        Err(ResamplingError::NotEnoughSamples(1))
    ));
}

#[test]
fn iterable_curves_sample_all_their_values() {
    let curve = ConstantCurve::new(ivl(1.0, 3.0), vec!['a', 'b', 'c']);
    assert_eq!(IterableCurve::domain(&curve), ivl(1.0, 3.0));
    let inside: Vec<char> = IterableCurve::sample_iter(&curve, 2.0).unwrap().collect();
    assert_eq!(inside, ['a', 'b', 'c']);
    assert!(IterableCurve::sample_iter(&curve, 3.5).is_none());
    let clamped: Vec<char> = IterableCurve::sample_iter_clamped(&curve, 3.5).collect();
    assert_eq!(clamped, ['a', 'b', 'c']);
}

/// Samples twice and three times the time.
struct Multiples;

impl IterableCurve<f32> for Multiples {
    fn domain(&self) -> Interval {
        ivl(1.0, 3.0)
    }

    fn sample_iter_unchecked(&self, t: f32) -> impl Iterator<Item = f32> {
        [2.0 * t, 3.0 * t].into_iter()
    }
}

#[test]
fn iterable_curves_clamp_the_time() {
    let samples = |t| Multiples.sample_iter_clamped(t).collect::<Vec<_>>();
    assert_eq!(samples(0.5), [2.0, 3.0]);
    assert_eq!(samples(2.5), [5.0, 7.5]);
    assert_eq!(samples(7.0), [6.0, 9.0]);
    assert!(Multiples.sample_iter(0.5).is_none());
}

#[test]
fn ranges_become_intervals() {
    assert_eq!(Interval::try_from(-2.0..=5.0).unwrap(), ivl(-2.0, 5.0));
    assert!(Interval::try_from(5.0..=-2.0).is_err());
    assert!(Interval::try_from(5.0..=5.0).is_err());
}
