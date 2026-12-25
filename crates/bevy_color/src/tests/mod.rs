//! Tests that compare all color types with each other and with published values.

mod components;
mod conversions;
mod operations;
mod palettes;
#[cfg(feature = "bevy_reflect")]
mod reflection;
#[cfg(any(feature = "encase", feature = "wgpu-types"))]
mod shader_types;

use crate::{
    test_colors::{TestColor, TEST_COLORS},
    Color, ColorToComponents, Hsla, Hsva, Hwba, Laba, Lcha, LinearRgba, Okhsla, Okhsva, Okhwba,
    Oklaba, Oklcha, Srgba, Xyza,
};

/// A color whose channels all differ, since [`TEST_COLORS`] only has corners of the sRGB cube.
///
/// - XYZ, sRGB, Lab, `LCh` and Oklab are examples in the documentation of version 0.4.6 of
///   <https://github.com/colour-science/colour>, for `XYZ_to_sRGB`, `XYZ_to_Lab`, `Jab_to_JCh`
///   and `XYZ_to_Oklab`. Linear RGB is the example for `RGB_to_HSV`, which is the same color.
/// - Oklch is Oklab in polar coordinates.
/// - HSL, HSV and HWB follow from sRGB by their definitions in
///   <https://www.w3.org/TR/css-color-4/#hsl-to-rgb> and `W = min(R, G, B)`,
///   `B = 1 - max(R, G, B)`.
/// - Okhsl and Okhsv are what <https://bottosson.github.io/misc/ok_color.h>, by the author of
///   these spaces, returns for sRGB. Okhwb is `W = (1 - S) * V`, `B = 1 - V`.
const BRICK: TestColor = TestColor {
    name: "brick",
    rgb: Srgba::new(0.7057393, 0.1924826, 0.2235416, 1.0),
    linear_rgb: LinearRgba::new(0.4562052, 0.0308107, 0.0409195, 1.0),
    hsl: Hsla::new(356.36918, 0.5714142, 0.449111, 1.0),
    hsv: Hsva::new(356.36918, 0.727261, 0.7057393, 1.0),
    hwb: Hwba::new(356.36918, 0.1924826, 0.2942607, 1.0),
    lab: Laba::new(0.4152788, 0.5263858, 0.2692318, 1.0),
    lch: Lcha::new(0.4152788, 0.5912426, 27.088488, 1.0),
    oklab: Oklaba::new(0.5163402, 0.154695, 0.0628958, 1.0),
    oklch: Oklcha::new(0.5163402, 0.1669923, 22.125643, 1.0),
    xyz: Xyza::new(0.2065401, 0.1219723, 0.0513695, 1.0),
    okhsl: Okhsla::new(22.145197, 0.8308786, 0.4398378, 1.0),
    okhsv: Okhsva::new(22.145197, 0.8494192, 0.716895, 1.0),
    okhwb: Okhwba::new(22.145197, 0.1079506, 0.283105, 1.0),
};

/// How far a channel other than a hue may be off.
const TOLERANCE: f32 = 0.001;

/// How far a hue may be off, in degrees.
const HUE_TOLERANCE: f32 = 0.1;

/// Below this, a color is so gray, dark or light that some of its channels mean nothing.
const COLORLESS: f32 = 0.01;

/// Every color for which there are published values in all color spaces. Leaves out the two that
/// differ from black and white by less than the precision of the longer conversions.
fn published_colors() -> impl Iterator<Item = &'static TestColor> {
    TEST_COLORS
        .iter()
        .filter(|color| !color.name.ends_with("_epsilon"))
        .chain([&BRICK])
}

/// The color in every color space, in the order of [`Color`]'s variants.
fn in_every_space(color: &TestColor) -> [Color; 13] {
    [
        color.rgb.into(),
        color.linear_rgb.into(),
        color.hsl.into(),
        color.hsv.into(),
        color.hwb.into(),
        color.lab.into(),
        color.lch.into(),
        color.oklab.into(),
        color.oklch.into(),
        color.xyz.into(),
        color.okhsl.into(),
        color.okhsv.into(),
        color.okhwb.into(),
    ]
}

/// The channels in the order in which the color type declares them.
fn channels(color: Color) -> [f32; 4] {
    match color {
        Color::Srgba(color) => color.to_f32_array(),
        Color::LinearRgba(color) => color.to_f32_array(),
        Color::Hsla(color) => color.to_f32_array(),
        Color::Hsva(color) => color.to_f32_array(),
        Color::Hwba(color) => color.to_f32_array(),
        Color::Laba(color) => color.to_f32_array(),
        Color::Lcha(color) => color.to_f32_array(),
        Color::Oklaba(color) => color.to_f32_array(),
        Color::Oklcha(color) => color.to_f32_array(),
        Color::Xyza(color) => color.to_f32_array(),
        Color::Okhsla(color) => color.to_f32_array(),
        Color::Okhsva(color) => color.to_f32_array(),
        Color::Okhwba(color) => color.to_f32_array(),
    }
}

/// The index of the hue in [`channels`].
fn hue_index(color: Color) -> Option<usize> {
    match color {
        Color::Srgba(_)
        | Color::LinearRgba(_)
        | Color::Laba(_)
        | Color::Oklaba(_)
        | Color::Xyza(_) => None,
        Color::Lcha(_) | Color::Oklcha(_) => Some(2),
        _ => Some(0),
    }
}

/// Which channels have a meaning. A gray has no hue, and black and white have no saturation.
fn meaningful_channels(color: Color) -> [bool; 4] {
    let visible = |value: f32| value > COLORLESS;
    let [_, second, third, _] = channels(color);
    match color {
        Color::Hsla(_) | Color::Okhsla(_) => {
            let saturation = visible(third) && visible(1.0 - third);
            [saturation && visible(second), saturation, true, true]
        }
        Color::Hsva(_) | Color::Okhsva(_) => [
            visible(third) && visible(second),
            visible(third),
            true,
            true,
        ],
        Color::Hwba(_) | Color::Okhwba(_) => [visible(1.0 - second - third), true, true, true],
        Color::Lcha(_) | Color::Oklcha(_) => [true, true, visible(second), true],
        _ => [true; 4],
    }
}

/// The angle between two hues in degrees, by the shorter way.
fn hue_difference(a: f32, b: f32) -> f32 {
    let difference = (a - b).abs() % 360.0;
    difference.min(360.0 - difference)
}

/// Checks that both colors are in the same color space and have the same channels.
#[track_caller]
fn assert_same_color(actual: impl Into<Color>, expected: impl Into<Color>, context: &str) {
    let (actual, expected) = (actual.into(), expected.into());
    assert_eq!(
        core::mem::discriminant(&actual),
        core::mem::discriminant(&expected),
        "{context}: {actual:?} is in another color space than {expected:?}"
    );
    let meaningful = meaningful_channels(expected);
    for (index, (a, b)) in channels(actual)
        .into_iter()
        .zip(channels(expected))
        .enumerate()
    {
        let same = if hue_index(expected) == Some(index) {
            hue_difference(a, b) < HUE_TOLERANCE
        } else {
            (a - b).abs() < TOLERANCE
        };
        assert!(
            same || !meaningful[index],
            "{context}: {actual:?} is not {expected:?}"
        );
    }
}

#[track_caller]
fn assert_close(actual: f32, expected: f32, tolerance: f32, context: &str) {
    assert!(
        (actual - expected).abs() < tolerance,
        "{context}: {actual} is not {expected}"
    );
}
