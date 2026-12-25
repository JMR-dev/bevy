//! Tests of functions of numbers, and of small types that wrap numbers.

use crate::{ops, AspectRatio, FloatOrd, FloatPow, IRect, Rect, URect, Vec2};
use alloc::string::ToString;
use core::{
    cmp::Ordering,
    f32::consts::{E, FRAC_PI_3, FRAC_PI_4, FRAC_PI_6, LN_10, LN_2, LOG10_2, LOG2_10, SQRT_2},
    hash::{Hash, Hasher},
};
use std::hash::DefaultHasher;

/// With the feature `libm`, these are other functions than without it. The expected values are
/// exact, or constants of the standard library.
#[test]
fn functions_have_their_known_values() {
    for (name, actual, expected) in [
        ("powf", ops::powf(2.0, 3.5), 8.0 * SQRT_2),
        ("exp", ops::exp(1.0), E),
        ("exp2", ops::exp2(-1.5), SQRT_2 / 4.0),
        ("ln", ops::ln(10.0), LN_10),
        ("log2", ops::log2(10.0), LOG2_10),
        ("log10", ops::log10(2.0), LOG10_2),
        ("cbrt", ops::cbrt(-27.0), -3.0),
        ("hypot", ops::hypot(5.0, -12.0), 13.0),
        ("sin", ops::sin(FRAC_PI_6), 0.5),
        ("cos", ops::cos(FRAC_PI_3), 0.5),
        ("tan", ops::tan(-FRAC_PI_4), -1.0),
        ("asin", ops::asin(-0.5), -FRAC_PI_6),
        ("acos", ops::acos(0.5), FRAC_PI_3),
        ("atan", ops::atan(-1.0), -FRAC_PI_4),
        // Both have the series x ± x²/2, of which `exp` and `ln` would lose the second part.
        ("exp_m1", ops::exp_m1(1e-3), 1.000_500_2e-3),
        ("ln_1p", ops::ln_1p(1e-3), 9.995_003e-4),
        // e^(ln 2) is 2, and e^(-ln 2) is 1/2.
        ("sinh", ops::sinh(LN_2), 0.75),
        ("cosh", ops::cosh(LN_2), 1.25),
        ("tanh", ops::tanh(LN_2), 0.6),
        ("asinh", ops::asinh(0.75), LN_2),
        ("acosh", ops::acosh(1.25), LN_2),
        ("atanh", ops::atanh(0.6), LN_2),
        ("rem_euclid", ops::rem_euclid(-7.5, 2.0), 0.5),
        ("rem_euclid", ops::rem_euclid(7.5, -2.0), 1.5),
        ("sqrt", ops::sqrt(2.0), SQRT_2),
        ("abs", ops::abs(-2.5), 2.5),
        ("copysign", ops::copysign(2.5, -0.0), -2.5),
        ("round", ops::round(-2.5), -3.0),
        ("floor", ops::floor(-2.5), -3.0),
        ("ceil", ops::ceil(-2.5), -2.0),
        ("fract", ops::fract(-2.75), -0.75),
        ("squared", FloatPow::squared(-3.0_f32), 9.0),
        ("cubed", FloatPow::cubed(-3.0_f32), -27.0),
    ] {
        let error = ops::abs(actual - expected) / ops::abs(expected);
        assert!(error < 1e-6, "{name}: {actual} is not {expected}");
    }
}

#[test]
fn aspect_ratios_are_width_by_height() {
    let wide = AspectRatio::try_from_pixels(1920, 1080).unwrap();
    assert_eq!(wide, AspectRatio::SIXTEEN_NINE);
    assert_eq!(wide.ratio(), 16.0 / 9.0);
    assert_eq!(wide.inverse().ratio(), 0.5625);
    assert_eq!(
        AspectRatio::try_from(Vec2::new(4.0, 3.0)),
        Ok(AspectRatio::FOUR_THREE)
    );
    let square = AspectRatio::try_new(5.0, 5.0).unwrap();
    for (ratio, expected) in [
        (wide, [true, false, false]),
        (square, [false, true, false]),
        (wide.inverse(), [false, false, true]),
    ] {
        let actual = [ratio.is_landscape(), ratio.is_square(), ratio.is_portrait()];
        assert_eq!(actual, expected, "{ratio:?}");
    }
}

#[test]
fn impossible_aspect_ratios_are_refused() {
    for (invalid, problem) in [
        (0.0, "zero"),
        (f32::INFINITY, "infinite"),
        (f32::NAN, "NaN"),
    ] {
        for (width, height) in [(invalid, 3.0), (3.0, invalid)] {
            let error = AspectRatio::try_new(width, height).unwrap_err();
            let expected = "AspectRatio error: width or height is ".to_string() + problem;
            assert_eq!(error.to_string(), expected);
        }
    }
}

#[test]
fn ordered_floats_compare_and_hash_consistently() {
    let hash = |value: f32| {
        let mut hasher = DefaultHasher::new();
        FloatOrd(value).hash(&mut hasher);
        hasher.finish()
    };
    let ascending = [f32::NAN, f32::NEG_INFINITY, -2.5, 0.0, 1.5, f32::INFINITY];
    for (index, &left) in ascending.iter().enumerate() {
        for (other, &right) in ascending.iter().enumerate() {
            let expected = index.cmp(&other);
            assert_eq!(FloatOrd(left).partial_cmp(&FloatOrd(right)), Some(expected));
            assert_eq!(hash(left) == hash(right), expected == Ordering::Equal);
        }
    }
    assert_eq!(-FloatOrd(1.5), FloatOrd(-1.5));
}

#[test]
fn rectangles_change_their_number_type() {
    let rect = Rect::new(1.5, 2.5, 4.5, 7.5);
    let [irect, urect] = [IRect::new(1, 2, 4, 7), IRect::new(-1, 2, 4, 7)];
    assert_eq!(rect.as_irect(), irect);
    assert_eq!(rect.as_urect(), URect::new(1, 2, 4, 7));
    assert_eq!(urect.as_rect(), Rect::new(-1.0, 2.0, 4.0, 7.0));
    assert_eq!(irect.as_urect(), URect::new(1, 2, 4, 7));
    assert_eq!(
        URect::new(1, 2, 4, 7).as_rect(),
        Rect::new(1.0, 2.0, 4.0, 7.0)
    );
    assert_eq!(URect::new(1, 2, 4, 7).as_irect(), irect);
}

#[test]
fn rectangles_have_an_area_and_a_place_in_others() {
    let inner = Rect::new(2.0, 3.0, 4.0, 9.0);
    assert_eq!(inner.area(), 12.0);
    let outer = Rect::new(1.0, 1.0, 9.0, 17.0);
    assert_eq!(inner.normalize(outer), Rect::new(0.125, 0.125, 0.375, 0.5));
}
