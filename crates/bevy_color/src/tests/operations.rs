//! Operations on every color type, by themselves and through [`Color`].

use core::fmt::Debug;

use super::{
    assert_close, assert_same_color, channels, hue_difference, hue_index, in_every_space, BRICK,
    HUE_TOLERANCE, TOLERANCE,
};
use crate::{
    color_difference::EuclideanDistance, test_colors::TEST_COLORS, Alpha, Color, ColorToComponents,
    Hue, LinearRgba, Luminance, Mix, Oklcha, Saturation, Srgba,
};
use bevy_math::TryStableInterpolate;

fn check_alpha<T: Alpha + ColorToComponents + Copy + Debug + PartialEq>(color: T) {
    let [a, b, c, _] = color.to_f32_array();
    let faded = T::from_f32_array([a, b, c, 0.25]);
    assert_eq!(color.with_alpha(0.25), faded);
    assert_eq!(faded.alpha(), 0.25);
    let mut changed = color;
    changed.set_alpha(0.25);
    assert_eq!(changed, faded);
}

#[test]
fn alpha_changes_no_other_channel() {
    check_alpha(BRICK.rgb);
    check_alpha(BRICK.linear_rgb);
    check_alpha(BRICK.hsl);
    check_alpha(BRICK.hsv);
    check_alpha(BRICK.hwb);
    check_alpha(BRICK.lab);
    check_alpha(BRICK.lch);
    check_alpha(BRICK.oklab);
    check_alpha(BRICK.oklch);
    check_alpha(BRICK.xyz);
    check_alpha(BRICK.okhsl);
    check_alpha(BRICK.okhsv);
    check_alpha(BRICK.okhwb);
    for color in in_every_space(&BRICK) {
        let [a, b, c, _] = channels(color);
        let faded = Alpha::with_alpha(&color, 0.25);
        assert_eq!(channels(faded), [a, b, c, 0.25]);
        assert_eq!(Alpha::alpha(&faded), 0.25);
        let mut changed = color;
        changed.set_alpha(0.25);
        assert_eq!(changed, faded);
    }
}

#[test]
fn opaque_and_transparent_include_values_out_of_range() {
    for (alpha, transparent, opaque) in [
        (-0.5, true, false),
        (0.0, true, false),
        (0.5, false, false),
        (1.0, false, true),
        (1.5, false, true),
    ] {
        let color = Color::WHITE.with_alpha(alpha);
        assert_eq!(color.is_fully_transparent(), transparent, "{alpha}");
        assert_eq!(color.is_fully_opaque(), opaque, "{alpha}");
        // An `f32` is its own alpha.
        assert_eq!(1.0.with_alpha(alpha).is_fully_opaque(), opaque, "{alpha}");
        let mut number = 0.5;
        number.set_alpha(alpha);
        assert_eq!(Alpha::alpha(&number), alpha);
    }
}

/// [`BRICK`]'s luminance in every space. In RGB that is Y of XYZ, and elsewhere the lightness.
/// Spaces without one use Oklch, as the documentation of [`Color`] says.
fn brick_luminances() -> [f32; 13] {
    let y = BRICK.xyz.y;
    let oklch = BRICK.oklch.lightness;
    let lab = BRICK.lab.lightness;
    let (hsl, okhsl) = (BRICK.hsl.lightness, BRICK.okhsl.lightness);
    [
        y, y, hsl, oklch, oklch, lab, lab, oklch, oklch, y, okhsl, oklch, oklch,
    ]
}

#[test]
fn luminance_changes_by_the_amount() {
    for (color, luminance) in in_every_space(&BRICK).into_iter().zip(brick_luminances()) {
        let context = alloc::format!("{color:?}");
        let check = |changed: Color, expected| {
            assert_eq!(changed.alpha(), 1.0, "{context}");
            assert_close(changed.luminance(), expected, 0.002, &context);
        };
        check(color, luminance);
        check(color.darker(0.05), luminance - 0.05);
        check(color.darker(0.03).darker(0.02), luminance - 0.05);
        check(color.lighter(0.05), luminance + 0.05);
        check(color.darker(2.0), 0.0);
        check(color.lighter(2.0), 1.0);
        if !matches!(color, Color::Srgba(_)) {
            check(color.with_luminance(0.6), 0.6);
        }
    }
}

/// [`Srgba`] takes the luminance as a gamma-encoded value but returns a linear one, so that only
/// 0 and 1 mean the same in both.
#[test]
fn srgba_with_luminance_keeps_the_chromaticity() {
    let color = Color::Srgba(BRICK.rgb);
    assert_close(color.with_luminance(1.0).luminance(), 1.0, 0.001, "1");
    assert_same_color(color.with_luminance(0.0), Srgba::BLACK, "0");
    let brighter = color.with_luminance(0.6).to_linear();
    let factor = brighter.red / BRICK.linear_rgb.red;
    assert!(factor > 1.0);
    let same_luminance = (brighter / factor).with_alpha(brighter.alpha);
    assert_same_color(same_luminance, BRICK.linear_rgb, "0.6");
}

/// Checks a change of hue: in the channel if there is one, else in Oklch.
#[track_caller]
fn check_hue(color: Color, changed: Color, hue: f32) {
    let context = alloc::format!("{color:?}");
    if let Some(index) = hue_index(color) {
        let mut expected = channels(color);
        expected[index] = hue;
        for (a, b) in channels(changed).into_iter().zip(expected) {
            assert_close(a, b, 1e-4, &context);
        }
    } else {
        let expected = BRICK.oklch.with_hue(hue);
        assert_same_color(Oklcha::from(changed), expected, &context);
    }
}

#[test]
fn hue_changes_alone() {
    for color in in_every_space(&BRICK) {
        let index = hue_index(color);
        let hue = index.map_or(BRICK.oklch.hue, |index| channels(color)[index]);
        assert!(hue_difference(color.hue(), hue) < HUE_TOLERANCE);

        check_hue(color, color.with_hue(50.0), 50.0);
        let mut changed = color;
        changed.set_hue(50.0);
        check_hue(color, changed, 50.0);
        // The hues of HSL, HSV and HWB are above 350 degrees, so that this passes 360.
        let rotated = (color.hue() + 30.0) % 360.0;
        check_hue(color, color.rotate_hue(30.0), rotated);
    }
}

#[test]
fn hue_trait_sets_the_channel() {
    /// Checks the trait on the color types themselves, which `Color` doesn't use throughout.
    macro_rules! check {
        ($($color: expr),+) => {$(
            let expected = $color.with_hue(50.0);
            let mut color = $color;
            Hue::set_hue(&mut color, 50.0);
            assert_eq!(color, expected);
            assert_eq!(Hue::with_hue(&$color, 50.0), expected);
            assert_eq!(Hue::hue(&color), 50.0);
        )+};
    }
    check!(BRICK.hsl, BRICK.hsv, BRICK.hwb, BRICK.lch);
    check!(BRICK.oklch, BRICK.okhsl, BRICK.okhsv, BRICK.okhwb);
}

/// The color with another saturation, by the definition of its space. RGB and the spaces without
/// a saturation use HSL, and Okhwb uses Okhsv.
fn with_brick_saturation(color: Color, saturation: f32) -> Color {
    match color {
        Color::Hsva(_) => BRICK.hsv.with_saturation(saturation).into(),
        Color::Okhsla(_) => BRICK.okhsl.with_saturation(saturation).into(),
        Color::Okhsva(_) | Color::Okhwba(_) => BRICK.okhsv.with_saturation(saturation).into(),
        _ => BRICK.hsl.with_saturation(saturation).into(),
    }
}

#[test]
fn saturation_changes_alone() {
    for color in in_every_space(&BRICK) {
        let context = alloc::format!("{color:?}");
        let saturation = match color {
            Color::Hsva(_) => BRICK.hsv.saturation,
            Color::Okhsla(_) => BRICK.okhsl.saturation,
            Color::Okhsva(_) | Color::Okhwba(_) => BRICK.okhsv.saturation,
            _ => BRICK.hsl.saturation,
        };
        assert_close(color.saturation(), saturation, TOLERANCE, &context);

        let expected = with_brick_saturation(color, 0.4).to_linear();
        assert_same_color(color.with_saturation(0.4).to_linear(), expected, &context);
        let mut changed = color;
        changed.set_saturation(0.4);
        assert_same_color(changed.to_linear(), expected, &context);
        assert_eq!(
            core::mem::discriminant(&changed),
            core::mem::discriminant(&color)
        );
    }
}

#[test]
fn saturation_trait_sets_the_channel() {
    fn check<T: Saturation + ColorToComponents + Copy + Debug + PartialEq>(color: T) {
        let [hue, _, third, alpha] = color.to_f32_array();
        let expected = T::from_f32_array([hue, 0.4, third, alpha]);
        assert_eq!(color.with_saturation(0.4), expected);
        assert_eq!(expected.saturation(), 0.4);
        let mut changed = color;
        changed.set_saturation(0.4);
        assert_eq!(changed, expected);
    }
    check(BRICK.hsl);
    check(BRICK.hsv);
    check(BRICK.okhsl);
    check(BRICK.okhsv);
}

/// A quarter of the way from [`BRICK`] to teal in the first color's space, by the definition of
/// linear interpolation. Hues take the shorter way around the circle.
fn quarter_way_to_teal(space: usize) -> [f32; 4] {
    let teal = TEST_COLORS.iter().find(|color| color.name == "teal");
    let from = in_every_space(&BRICK)[space];
    let to = channels(in_every_space(teal.unwrap())[space]);
    let hue = hue_index(from);
    let from = channels(from);
    core::array::from_fn(|index| {
        let mut difference = to[index] - from[index];
        if hue == Some(index) && difference.abs() > 180.0 {
            difference -= 360.0 * difference.signum();
        }
        from[index] + 0.25 * difference
    })
}

#[test]
fn mixing_stays_in_the_first_colors_space() {
    let teal = Color::srgb(0.0, 0.5, 0.5);
    let brick = in_every_space(&BRICK);
    for (space, color) in brick.into_iter().enumerate() {
        let context = alloc::format!("{color:?}");
        let check = |mixed: Color| {
            assert_eq!(
                core::mem::discriminant(&mixed),
                core::mem::discriminant(&color)
            );
            let hue = hue_index(color);
            let expected = quarter_way_to_teal(space);
            for (index, (a, b)) in channels(mixed).into_iter().zip(expected).enumerate() {
                if hue == Some(index) {
                    assert!(hue_difference(a, b) < HUE_TOLERANCE, "{context}: {a} {b}");
                } else {
                    assert_close(a, b, TOLERANCE, &context);
                }
            }
        };
        check(color.mix(&teal, 0.25));
        let mut mixed = color;
        mixed.mix_assign(teal, 0.25);
        check(mixed);

        // Interpolation needs both colors in the same space.
        let same_space = color.mix(&teal, 1.0);
        check(color.try_interpolate_stable(&same_space, 0.25).unwrap());
        for (other, color_in_other_space) in brick.iter().enumerate() {
            let result = color.try_interpolate_stable(color_in_other_space, 0.25);
            assert_eq!(result.is_ok(), other == space, "{context}");
        }
    }
}

#[track_caller]
fn check_distance(color: Color, other: Color, expected: f32, tolerance: f32) {
    let context = alloc::format!("{color:?} to {other:?}");
    // Alpha doesn't count.
    let distance = color.distance(&other.with_alpha(0.5));
    assert_close(distance, expected, tolerance, &context);
    let ratio = color.distance_squared(&other) / (distance * distance);
    assert_close(ratio, 1.0, 1e-4, &context);
}

/// A step in one channel of RGB is as long as the difference, but only in the color's own space.
#[test]
fn rgb_colors_measure_distance_in_their_own_channels() {
    let srgb = BRICK.rgb.with_red(BRICK.rgb.red + 0.1);
    check_distance(BRICK.rgb.into(), srgb.into(), 0.1, TOLERANCE);
    let linear = BRICK.linear_rgb.with_red(BRICK.linear_rgb.red + 0.1);
    check_distance(BRICK.linear_rgb.into(), linear.into(), 0.1, TOLERANCE);
}

/// Oklab measures the distance in its own channels, and the other spaces in Oklch, where the hue
/// counts in degrees. The two only differ if the hue does.
#[test]
fn other_colors_measure_distance_in_oklab_or_oklch() {
    let brick = BRICK.oklch;
    for (lightness, chroma, hue) in [(0.1, 0.0, 0.0), (0.0, 0.05, 0.0), (0.0, 0.05, 10.0)] {
        let other = Oklcha::lch(
            brick.lightness + lightness,
            brick.chroma + chroma,
            brick.hue + hue,
        );
        let in_oklch = bevy_math::Vec3::new(lightness, chroma, hue).length();
        // The law of cosines gives the distance in the plane of a and b.
        let angle = bevy_math::ops::cos(hue.to_radians());
        let in_plane_squared = brick.chroma * brick.chroma + other.chroma * other.chroma
            - 2.0 * brick.chroma * other.chroma * angle;
        let in_oklab = bevy_math::ops::sqrt(lightness * lightness + in_plane_squared);
        // The conversions' error in the hue adds to a distance in Oklch, but not in Oklab.
        let hue_error = if hue == 0.0 { 0.005 } else { HUE_TOLERANCE };

        for color in in_every_space(&BRICK) {
            match color {
                Color::Srgba(_) | Color::LinearRgba(_) => {}
                Color::Oklaba(_) => check_distance(color, other.into(), in_oklab, TOLERANCE),
                _ => check_distance(color, other.into(), in_oklch, hue_error),
            }
        }
    }
}

#[test]
fn an_unchanged_luminance_changes_nothing() {
    let color = BRICK.linear_rgb;
    assert_eq!(color.lighter(0.0), color);
    assert_eq!(LinearRgba::WHITE.lighter(0.5), LinearRgba::WHITE);
    assert_eq!(LinearRgba::BLACK.darker(0.5), LinearRgba::BLACK);
}
