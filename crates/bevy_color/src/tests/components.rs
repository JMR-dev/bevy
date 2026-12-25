//! Constructors, channel setters, arithmetic and packing. What to expect follows from the names of
//! the channels and from each type's documentation.

use core::fmt::Debug;

use super::{assert_close, hue_difference};
use crate::{
    Color, ColorToComponents, ColorToPacked, HexColorError, Hsla, Hsva, Hwba, Laba, Lcha,
    LinearRgba, Luminance, Okhsla, Okhsva, Okhwba, Oklaba, Oklcha, Srgba, Xyza,
};
use bevy_math::{Vec3, Vec4, VectorSpace};

const CHANNELS: [f32; 4] = [0.1, 0.2, 0.3, 0.4];
const OPAQUE: [f32; 4] = [0.1, 0.2, 0.3, 1.0];

/// Checks every way to build a color from numbers and to take it apart, given a color with
/// [`CHANNELS`] and one with [`OPAQUE`].
#[track_caller]
fn check_components<T>(color: T, opaque: T)
where
    T: ColorToComponents + Copy + PartialEq + Debug,
{
    let rgb = [0.1, 0.2, 0.3];
    assert_eq!(T::from_f32_array(CHANNELS), color);
    assert_eq!(T::from_f32_array_no_alpha(rgb), opaque);
    assert_eq!(T::from_vec4(Vec4::from_array(CHANNELS)), color);
    assert_eq!(T::from_vec3(Vec3::from_array(rgb)), opaque);
    assert_eq!(color.to_f32_array(), CHANNELS);
    assert_eq!(color.to_f32_array_no_alpha(), rgb);
    assert_eq!(color.to_vec4(), Vec4::from_array(CHANNELS));
    assert_eq!(color.to_vec3(), Vec3::from_array(rgb));
}

/// Checks the type's struct literal against its constructors, and against [`Color`]'s.
macro_rules! check_constructors {
    ($ty: ident, [$($channel: ident),+], $opaque: ident, $color: ident, $color_opaque: ident) => {
        let [$($channel),+] = CHANNELS;
        let color = $ty { $($channel),+ };
        assert_eq!($ty::new(0.1, 0.2, 0.3, 0.4), color);
        assert_eq!(Color::$color(0.1, 0.2, 0.3, 0.4), Color::$ty(color));
        let [$($channel),+] = OPAQUE;
        let opaque = $ty { $($channel),+ };
        assert_eq!($ty::$opaque(0.1, 0.2, 0.3), opaque);
        assert_eq!(Color::$color_opaque(0.1, 0.2, 0.3), Color::$ty(opaque));
        check_components(color, opaque);
    };
}

#[test]
fn numbers_become_the_documented_channels() {
    check_constructors!(Srgba, [red, green, blue, alpha], rgb, srgba, srgb);
    check_constructors!(
        LinearRgba,
        [red, green, blue, alpha],
        rgb,
        linear_rgba,
        linear_rgb
    );
    check_constructors!(Hsla, [hue, saturation, lightness, alpha], hsl, hsla, hsl);
    check_constructors!(Hsva, [hue, saturation, value, alpha], hsv, hsva, hsv);
    check_constructors!(Hwba, [hue, whiteness, blackness, alpha], hwb, hwba, hwb);
    check_constructors!(Laba, [lightness, a, b, alpha], lab, laba, lab);
    check_constructors!(Lcha, [lightness, chroma, hue, alpha], lch, lcha, lch);
    check_constructors!(Oklaba, [lightness, a, b, alpha], lab, oklaba, oklab);
    check_constructors!(Oklcha, [lightness, chroma, hue, alpha], lch, oklcha, oklch);
    check_constructors!(Xyza, [x, y, z, alpha], xyz, xyza, xyz);
    check_constructors!(
        Okhsla,
        [hue, saturation, lightness, alpha],
        hsl,
        okhsla,
        okhsl
    );
    check_constructors!(Okhsva, [hue, saturation, value, alpha], hsv, okhsva, okhsv);
    check_constructors!(
        Okhwba,
        [hue, whiteness, blackness, alpha],
        hwb,
        okhwba,
        okhwb
    );
}

#[test]
fn setters_change_only_their_channel() {
    /// Checks `with_*` methods, which are named after the field.
    macro_rules! check_setters {
        ($ty: ident, $($setter: ident: $channel: ident),+) => {
            let color = $ty::from_f32_array(CHANNELS);
            $(assert_eq!(color.$setter(0.9), $ty { $channel: 0.9, ..color });)+
        };
    }
    check_setters!(Srgba, with_red: red, with_green: green, with_blue: blue);
    check_setters!(LinearRgba, with_red: red, with_green: green, with_blue: blue);
    check_setters!(Hsla, with_saturation: saturation, with_lightness: lightness);
    check_setters!(Hsva, with_saturation: saturation, with_value: value);
    check_setters!(Hwba, with_whiteness: whiteness, with_blackness: blackness);
    check_setters!(Laba, with_lightness: lightness);
    check_setters!(Lcha, with_lightness: lightness, with_chroma: chroma);
    check_setters!(Oklaba, with_lightness: lightness, with_a: a, with_b: b);
    check_setters!(Oklcha, with_lightness: lightness, with_chroma: chroma);
    check_setters!(Xyza, with_x: x, with_y: y, with_z: z);
    check_setters!(Okhsla, with_saturation: saturation, with_lightness: lightness);
    check_setters!(Okhsva, with_saturation: saturation, with_value: value);
    check_setters!(Okhwba, with_whiteness: whiteness, with_blackness: blackness);
}

#[test]
fn bytes_and_arrays_become_srgba() {
    let color = Color::Srgba(Srgba::new(0.2, 0.4, 0.6, 0.8));
    let opaque = Color::Srgba(Srgba::new(0.2, 0.4, 0.6, 1.0));
    assert_eq!(Color::srgba_from_array([0.2, 0.4, 0.6, 0.8]), color);
    assert_eq!(Color::srgb_from_array([0.2, 0.4, 0.6]), opaque);
    // 51 is 0x33, and a fifth of 255.
    assert_eq!(Color::srgba_u8(51, 102, 153, 204), color);
    assert_eq!(Color::srgb_u8(51, 102, 153), opaque);
    assert_eq!(Color::srgba_from_u8_array([51, 102, 153, 204]), color);
    assert_eq!(Color::srgb_from_u8_array([51, 102, 153]), opaque);
    assert_eq!(Color::srgba_u32(0x336699CC), color);
    assert_eq!(Color::srgb_u32(0x336699), opaque);
    assert_eq!(Color::from_hex("#336699CC"), Ok(color));
    assert_eq!(Color::from_hex("#33669"), Err(HexColorError::Length));
}

/// The fifth of a byte in each channel, and the rounding and clamping of others.
fn check_packing<T: ColorToPacked + ColorToComponents>() {
    let bytes = [51, 102, 153, 204];
    assert_eq!(T::from_u8_array(bytes).to_f32_array(), [0.2, 0.4, 0.6, 0.8]);
    assert_eq!(
        T::from_u8_array_no_alpha([51, 102, 153]).to_f32_array(),
        [0.2, 0.4, 0.6, 1.0]
    );
    // 0.5 * 255 is 127.5, which rounds away from zero.
    let color = [0.2, 0.5, 1.5, -0.5];
    assert_eq!(T::from_f32_array(color).to_u8_array(), [51, 128, 255, 0]);
    assert_eq!(
        T::from_f32_array(color).to_u8_array_no_alpha(),
        [51, 128, 255]
    );
}

#[test]
fn packing_rounds_and_clamps() {
    check_packing::<Srgba>();
    check_packing::<LinearRgba>();
    // The first channel is in the lowest byte.
    assert_eq!(LinearRgba::new(0.2, 0.4, 0.6, 0.8).as_u32(), 0xCC996633);
}

#[test]
fn hex_strings_leave_out_full_alpha() {
    assert_eq!(Srgba::rgb_u8(3, 169, 244).to_hex(), "#03A9F4");
    assert_eq!(Srgba::rgba_u8(3, 169, 244, 15).to_hex(), "#03A9F40F");
}

#[test]
fn hex_strings_with_other_letters_are_refused() {
    for text in ["12x", "123x", "12345x", "1234567x"] {
        assert!(matches!(Srgba::hex(text), Err(HexColorError::Parse(_))));
    }
}

/// The type documentation of [`LinearRgba`] and [`Color`] names white with full alpha.
#[test]
fn default_colors() {
    let white = Color::LinearRgba(LinearRgba::new(1.0, 1.0, 1.0, 1.0));
    assert_eq!(Color::default(), white);
    for (name, color) in [
        ("Srgba", Srgba::default().into()),
        ("LinearRgba", LinearRgba::default().into()),
        ("Hsla", Hsla::default().into()),
        ("Hsva", Hsva::default().into()),
        ("Laba", Laba::default().into()),
        ("Lcha", Lcha::default().into()),
        ("Oklaba", Oklaba::default().into()),
        ("Oklcha", Oklcha::default().into()),
        ("Okhsla", Okhsla::default().into()),
        ("Okhsva", Okhsva::default().into()),
    ] {
        let color: Color = color;
        super::assert_same_color(color.to_linear(), LinearRgba::WHITE, name);
    }
    super::assert_same_color(LinearRgba::from(Xyza::default()), LinearRgba::BLACK, "Xyza");
}

/// The two HWB types are black by default, like [`Xyza`] but unlike all others. Whether that is
/// intended isn't documented, so this only checks that the color is an opaque gray.
#[test]
fn default_hwb_colors_are_opaque_grays() {
    let hwba = Hwba::default();
    let okhwba = Okhwba::default();
    assert_eq!((hwba.whiteness + hwba.blackness, hwba.alpha), (1.0, 1.0));
    assert_eq!(
        (okhwba.whiteness + okhwba.blackness, okhwba.alpha),
        (1.0, 1.0)
    );
}

/// Successive hues are apart by the golden angle's complement: 360 degrees divided by the golden
/// ratio.
#[test]
fn dispersed_hues_follow_the_golden_ratio() {
    let ratio = (1.0 + bevy_math::ops::sqrt(5.0)) / 2.0;
    for index in 0..20 {
        let expected = 360.0 * (index as f32 / ratio).fract();
        for hue in [
            Hsla::sequential_dispersed(index).hue,
            Lcha::sequential_dispersed(index).hue,
            Oklcha::sequential_dispersed(index).hue,
            Okhsla::sequential_dispersed(index).hue,
        ] {
            let difference = hue_difference(hue, expected);
            assert_close(difference, 0.0, 0.001, "difference in hue");
        }
    }
}

/// Checks the operators of a vector space on each channel.
fn check_vector_space<T>()
where
    T: VectorSpace<Scalar = f32>
        + ColorToComponents
        + Copy
        + Debug
        + PartialEq
        + core::ops::AddAssign
        + core::ops::SubAssign
        + core::ops::MulAssign<f32>
        + core::ops::DivAssign<f32>,
    f32: core::ops::Mul<T, Output = T>,
{
    // Sums, differences and products of these numbers are exact.
    let a = T::from_f32_array([1.0, 2.0, 3.0, 4.0]);
    let b = T::from_f32_array([8.0, 6.0, 0.5, 1.0]);
    let sum = T::from_f32_array([9.0, 8.0, 3.5, 5.0]);
    let difference = T::from_f32_array([-7.0, -4.0, 2.5, 3.0]);
    let double = T::from_f32_array([2.0, 4.0, 6.0, 8.0]);
    let half = T::from_f32_array([0.5, 1.0, 1.5, 2.0]);

    assert_eq!(a + b, sum);
    assert_eq!(a - b, difference);
    assert_eq!(-a, T::from_f32_array([-1.0, -2.0, -3.0, -4.0]));
    assert_eq!(a * 2.0, double);
    assert_eq!(2.0 * a, double);
    assert_eq!(a / 2.0, half);
    assert_eq!(T::ZERO, T::from_f32_array([0.0; 4]));

    let mut color = a;
    color += b;
    assert_eq!(color, sum);
    color -= b;
    assert_eq!(color, a);
    color *= 2.0;
    assert_eq!(color, double);
    color /= 4.0;
    assert_eq!(color, half);
}

#[test]
fn operators_work_on_each_channel() {
    check_vector_space::<Srgba>();
    check_vector_space::<LinearRgba>();
    check_vector_space::<Laba>();
    check_vector_space::<Oklaba>();
    check_vector_space::<Xyza>();
}

#[test]
fn primaries_default_to_srgb() {
    use crate::{Chromaticity, RgbPrimaries};

    // IEC 61966-2-1 gives sRGB these primaries, and D65 as its white.
    let white = Chromaticity::new(0.3127, 0.3290);
    assert_eq!(Chromaticity::default(), white);
    let expected = RgbPrimaries {
        red: Chromaticity::new(0.64, 0.33),
        green: Chromaticity::new(0.30, 0.60),
        blue: Chromaticity::new(0.15, 0.06),
        white,
    };
    assert_eq!(RgbPrimaries::default(), expected);
}

/// A gray's Oklab lightness is the cube root of its linear value. These values are below 2^-126,
/// the smallest normal number.
#[test]
fn oklab_lightness_of_subnormal_grays() {
    let lightness = |value| Oklaba::from(LinearRgba::rgb(value, value, value)).luminance();
    for (exponent, root_exponent) in [(-129.0, -43.0), (-141.0, -47.0)] {
        let expected = bevy_math::ops::powf(2.0, root_exponent);
        let actual = lightness(bevy_math::ops::powf(2.0, exponent));
        assert_close(actual / expected, 1.0, 0.01, "relative lightness");
    }
    assert!(lightness(f32::NAN).is_nan());
}
