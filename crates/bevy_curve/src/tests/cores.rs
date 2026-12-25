//! What curve cores keep of their samples, and which ones they refuse.

use super::ivl;
use crate::{
    cores::{
        ChunkedUnevenCore, ChunkedUnevenCoreError, EvenCoreError, InterpolationDatum,
        UnevenCoreError,
    },
    Curve, EvenCore, Interval, SampleAutoCurve, SampleCurve, UnevenCore, UnevenSampleAutoCurve,
    UnevenSampleCurve,
};
use bevy_math::VectorSpace;

use InterpolationDatum::{Between, Exact, LeftTail, RightTail};

/// Out of order, and with two times that don't count.
const KEYFRAMES: [(f32, char); 5] = [
    (5.0, 'c'),
    (f32::INFINITY, 'x'),
    (1.0, 'a'),
    (f32::NAN, 'y'),
    (2.0, 'b'),
];

#[test]
fn even_samples_know_their_times() {
    let core = EvenCore::new(ivl(2.0, 6.0), ['a', 'b', 'c']).unwrap();
    assert_eq!(core.domain(), ivl(2.0, 6.0));
    assert_eq!(core.sample_interp_timed(1.0), LeftTail((2.0, &'a')));
    let between = Between((2.0, &'a'), (4.0, &'b'), 0.25);
    assert_eq!(core.sample_interp_timed(2.5), between);
    assert_eq!(core.sample_interp_timed(9.0), RightTail((6.0, &'c')));
}

#[test]
fn even_samples_need_two_values_and_an_end() {
    assert!(matches!(
        EvenCore::new(Interval::UNIT, ['a']),
        Err(EvenCoreError::NotEnoughSamples { samples: 1 })
    ));
    assert!(matches!(
        EvenCore::new(ivl(0.0, f32::INFINITY), ['a', 'b']),
        Err(EvenCoreError::UnboundedDomain)
    ));
}

#[test]
fn keyframes_are_sorted_and_filtered() {
    let core = UnevenCore::new(KEYFRAMES).unwrap();
    assert_eq!(core.times, [1.0, 2.0, 5.0]);
    assert_eq!(core.samples, ['a', 'b', 'c']);
    assert_eq!(core.domain(), ivl(1.0, 5.0));
    assert_eq!(core.sample_interp_timed(0.0), LeftTail((1.0, &'a')));
    assert_eq!(core.sample_interp_timed(2.0), Exact((2.0, &'b')));
    let between = Between((2.0, &'b'), (5.0, &'c'), 0.5);
    assert_eq!(core.sample_interp_timed(3.5), between);
    assert_eq!(core.sample_interp_timed(6.0), RightTail((5.0, &'c')));

    assert!(matches!(
        UnevenCore::new([(0.0, 'a'), (-0.0, 'b'), (f32::NAN, 'c')]),
        Err(UnevenCoreError::NotEnoughSamples { samples: 1 })
    ));
}

#[test]
fn moved_keyframes_are_sorted_again() {
    let core = UnevenCore::new(KEYFRAMES).unwrap();
    let mirrored = core.clone().map_sample_times(|t| -2.0 * t);
    assert_eq!(mirrored.times, [-10.0, -4.0, -2.0]);
    assert_eq!(mirrored.samples, ['c', 'b', 'a']);

    // 1 and 2 are both half away from 1.5, so one of them has to go.
    let folded = core.map_sample_times(|t| (t - 1.5).abs());
    assert_eq!(folded.times, [0.5, 3.5]);
    assert!(matches!(folded.samples[..], ['a' | 'b', 'c']));
}

#[test]
fn chunks_belong_to_their_times() {
    let times = [5.0, f32::NAN, 1.0, 2.0, 1.0];
    let values = ['a', 'b', 'c', 'd', 'e', 'f'];
    let given = ChunkedUnevenCore::new(times, values, 2).unwrap();
    let inferred = ChunkedUnevenCore::new_width_inferred(times, values).unwrap();
    for core in [given, inferred] {
        assert_eq!(core.times, [1.0, 2.0, 5.0]);
        assert_eq!(core.values, values);
        assert_eq!(core.width(), 2);
        assert_eq!(core.domain(), ivl(1.0, 5.0));
        let between = Between((2.0, &['c', 'd'][..]), (5.0, &['e', 'f'][..]), 0.5);
        assert_eq!(core.sample_interp_timed(3.5), between);
    }
}

#[test]
fn chunks_have_to_fit_their_times() {
    use ChunkedUnevenCoreError::*;
    let new =
        |times: [f32; 3], values: [char; 4], width| ChunkedUnevenCore::new(times, values, width);
    let times = [1.0, 2.0, 5.0];
    let values = ['a', 'b', 'c', 'd'];
    assert!(matches!(new(times, values, 0), Err(ZeroWidth)));
    assert!(matches!(
        new([1.0, 1.0, f32::NAN], values, 4),
        Err(NotEnoughSamples { samples: 1 })
    ));
    assert!(matches!(
        new(times, values, 2),
        Err(MismatchedLengths {
            expected: 6,
            actual: 4
        })
    ));

    assert!(matches!(
        ChunkedUnevenCore::new_width_inferred([1.0, 1.0], values),
        Err(NotEnoughSamples { samples: 1 })
    ));
    assert!(matches!(
        ChunkedUnevenCore::new_width_inferred(times, values),
        Err(NonDivisibleLengths {
            values_len: 4,
            times_len: 3
        })
    ));
    assert!(matches!(
        ChunkedUnevenCore::<char>::new_width_inferred(times, []),
        Err(ZeroWidth)
    ));
}

#[test]
fn sample_curves_pass_on_errors() {
    let lerp = |x: &f32, y: &f32, t: f32| x.lerp(*y, t);
    assert!(SampleCurve::new(Interval::EVERYWHERE, [1.0, 2.0], lerp).is_err());
    assert!(SampleAutoCurve::new(Interval::UNIT, [1.0]).is_err());
    assert!(UnevenSampleCurve::new([(1.0, 2.0)], lerp).is_err());
    assert!(UnevenSampleAutoCurve::new([(1.0, 2.0)]).is_err());
}

#[test]
fn sample_curves_interpolate_between_their_samples() {
    let curve = SampleAutoCurve::new(ivl(2.0, 6.0), [1.0, 5.0, 2.0]).unwrap();
    assert_eq!(curve.domain(), ivl(2.0, 6.0));
    assert_eq!(curve.sample(3.0), Some(3.0));
    assert_eq!(curve.sample_clamped(7.0), 2.0);
}

#[test]
fn moving_the_times_of_a_curve_moves_its_samples() {
    let keyframes = [(1.0, 10.0), (2.0, 20.0), (5.0, 80.0)];
    let lerp = |x: &f32, y: &f32, t: f32| x.lerp(*y, t);
    let explicit = UnevenSampleCurve::new(keyframes, lerp).unwrap();
    let automatic = UnevenSampleAutoCurve::new(keyframes).unwrap();
    let explicit = explicit.map_sample_times(|t| 2.0 * t + 1.0);
    let automatic = automatic.map_sample_times(|t| 2.0 * t + 1.0);
    assert_eq!(explicit.domain(), ivl(3.0, 11.0));
    assert_eq!(automatic.domain(), ivl(3.0, 11.0));
    // 8 is halfway between 5 and 11, the new times of the last two.
    assert_eq!(explicit.sample(8.0), Some(50.0));
    assert_eq!(automatic.sample(8.0), Some(50.0));
}
