//! Conversions between all pairs of color spaces, compared with published values.

use super::{assert_same_color, in_every_space, published_colors};
use crate::{
    Color, Hsla, Hsva, Hwba, Laba, Lcha, LinearRgba, Okhsla, Okhsva, Okhwba, Oklaba, Oklcha, Srgba,
    Xyza,
};

/// Converts to each color space, in the order of [`Color`]'s variants.
const CONVERSIONS: [fn(Color) -> Color; 13] = [
    |color| Srgba::from(color).into(),
    |color| LinearRgba::from(color).into(),
    |color| Hsla::from(color).into(),
    |color| Hsva::from(color).into(),
    |color| Hwba::from(color).into(),
    |color| Laba::from(color).into(),
    |color| Lcha::from(color).into(),
    |color| Oklaba::from(color).into(),
    |color| Oklcha::from(color).into(),
    |color| Xyza::from(color).into(),
    |color| Okhsla::from(color).into(),
    |color| Okhsva::from(color).into(),
    |color| Okhwba::from(color).into(),
];

#[test]
fn every_pair_of_spaces_matches_published_values() {
    for color in published_colors() {
        let spaces = in_every_space(color);
        for source in spaces {
            for (convert, expected) in CONVERSIONS.iter().zip(spaces) {
                let context = alloc::format!("{} from {source:?}", color.name);
                assert_same_color(convert(source), expected, &context);
            }
        }
    }
}

#[test]
fn conversions_keep_alpha() {
    for color in published_colors() {
        for source in in_every_space(color) {
            for convert in CONVERSIONS {
                let converted = convert(source.with_alpha(0.25));
                assert_eq!(converted.alpha(), 0.25, "{source:?} to {converted:?}");
            }
        }
    }
}

#[test]
fn to_linear_and_to_srgba_match_published_values() {
    for color in published_colors() {
        for source in in_every_space(color) {
            assert_same_color(source.to_linear(), color.linear_rgb, color.name);
            assert_same_color(source.to_srgba(), color.rgb, color.name);
        }
    }
}

/// The colors that were chosen at random for the table of examples in
/// <https://en.wikipedia.org/wiki/HSL_and_HSV#Examples>, as R, G and B, H, the saturation and value
/// of HSV, and the saturation and lightness of HSL. HWB follows from RGB, as
/// `W = min(R, G, B)` and `B = 1 - max(R, G, B)`.
#[test]
fn hue_based_spaces_match_the_examples_of_wikipedia() {
    let examples = [
        ([0.628, 0.643, 0.142], 61.8, [0.779, 0.643], [0.638, 0.393]),
        ([0.255, 0.104, 0.918], 251.1, [0.887, 0.918], [0.832, 0.511]),
        ([0.116, 0.675, 0.255], 134.9, [0.828, 0.675], [0.707, 0.396]),
        ([0.941, 0.785, 0.053], 49.5, [0.944, 0.941], [0.893, 0.497]),
        ([0.704, 0.187, 0.897], 283.7, [0.792, 0.897], [0.775, 0.542]),
        ([0.931, 0.463, 0.316], 14.3, [0.661, 0.931], [0.817, 0.624]),
        ([0.998, 0.974, 0.532], 56.9, [0.467, 0.998], [0.991, 0.765]),
        ([0.099, 0.795, 0.591], 162.4, [0.875, 0.795], [0.779, 0.447]),
        ([0.211, 0.149, 0.597], 248.3, [0.750, 0.597], [0.601, 0.373]),
        ([0.495, 0.493, 0.721], 240.5, [0.316, 0.721], [0.290, 0.607]),
    ];
    for (rgb, hue, hsv, hsl) in examples {
        let [red, green, blue] = rgb;
        let color = Color::srgb(red, green, blue);
        let (white, black) = (red.min(green).min(blue), 1.0 - red.max(green).max(blue));
        for (convert, expected) in CONVERSIONS[2..5].iter().zip([
            Color::hsl(hue, hsl[0], hsl[1]),
            Color::hsv(hue, hsv[0], hsv[1]),
            Color::hwb(hue, white, black),
        ]) {
            // The table's numbers are rounded, so the last digit may differ.
            let actual = super::channels(convert(color));
            let expected = super::channels(expected);
            assert!(
                super::hue_difference(actual[0], expected[0]) < 0.3,
                "{rgb:?}: {actual:?} is not {expected:?}"
            );
            for index in 1..4 {
                super::assert_close(actual[index], expected[index], 0.002, "rounded");
            }
        }
    }
}

/// Hues are angles, so whole turns make no difference:
/// <https://www.w3.org/TR/css-color-4/#hue-syntax>.
#[test]
fn hues_beyond_a_full_turn_wrap() {
    let from_hue: [fn(f32) -> Color; 3] = [
        |hue| Color::hsl(hue, 1.0, 0.5),
        |hue| Color::hsv(hue, 1.0, 1.0),
        |hue| Color::hwb(hue, 0.0, 0.0),
    ];
    for (hue, rgb) in [
        (-30.0, Srgba::rgb(1.0, 0.0, 0.5)),
        (-60.0, Srgba::rgb(1.0, 0.0, 1.0)),
        (-120.0, Srgba::BLUE),
        (-480.0, Srgba::BLUE),
        (390.0, Srgba::rgb(1.0, 0.5, 0.0)),
        (360.0, Srgba::RED),
        // This plus 360 is 360 again after rounding.
        (-1e-9, Srgba::RED),
    ] {
        for convert in from_hue {
            let color = convert(hue);
            assert_same_color(color.to_srgba(), rgb, &alloc::format!("{color:?}"));
        }
    }
}
