//! Reflection finds the fields under their names, and rebuilds a value from a dynamic one.

use super::{in_every_space, BRICK};
use crate::{Chromaticity, Color, ColorCurve, ColorToComponents, LinearRgba, RgbPrimaries};
use alloc::boxed::Box;
use bevy_reflect::{
    structs::Struct, ApplyError, FromReflect, GetPath, PartialReflect, Reflect, ReflectKind,
};
use core::fmt::Debug;

#[track_caller]
fn check_channels<T>(color: T, names: [&str; 3])
where
    T: ColorToComponents + Struct + FromReflect + Copy + Debug + PartialEq,
{
    let [first, second, third] = names;
    let names = [first, second, third, "alpha"];
    assert_eq!(color.field_len(), names.len());
    for (name, channel) in names.into_iter().zip(color.to_f32_array()) {
        let field = color.field(name).unwrap();
        assert_eq!(field.try_downcast_ref::<f32>(), Some(&channel), "{name}");
    }

    let dynamic = color.to_dynamic_struct().unwrap();
    assert_eq!(T::from_reflect(&dynamic), Some(color));
    let mut other = T::from_f32_array([0.0; 4]);
    other.apply(&dynamic);
    assert_eq!(other, color);
}

#[test]
fn channels_have_their_names() {
    check_channels(BRICK.rgb, ["red", "green", "blue"]);
    check_channels(BRICK.linear_rgb, ["red", "green", "blue"]);
    check_channels(BRICK.hsl, ["hue", "saturation", "lightness"]);
    check_channels(BRICK.hsv, ["hue", "saturation", "value"]);
    check_channels(BRICK.hwb, ["hue", "whiteness", "blackness"]);
    check_channels(BRICK.lab, ["lightness", "a", "b"]);
    check_channels(BRICK.lch, ["lightness", "chroma", "hue"]);
    check_channels(BRICK.oklab, ["lightness", "a", "b"]);
    check_channels(BRICK.oklch, ["lightness", "chroma", "hue"]);
    check_channels(BRICK.xyz, ["x", "y", "z"]);
    check_channels(BRICK.okhsl, ["hue", "saturation", "lightness"]);
    check_channels(BRICK.okhsv, ["hue", "saturation", "value"]);
    check_channels(BRICK.okhwb, ["hue", "whiteness", "blackness"]);
}

#[test]
fn color_keeps_its_space() {
    for color in in_every_space(&BRICK) {
        let dynamic = color.to_dynamic().unwrap();
        assert_eq!(Color::from_reflect(&*dynamic), Some(color));
        let mut other = Color::WHITE;
        other.apply(&*dynamic);
        assert_eq!(other, color);
    }
}

/// Checks that a value of another type is handed back, and changes nothing.
#[track_caller]
fn refuses_other_types<T: Reflect + Copy + Debug + PartialEq>(value: T) {
    let mut changed = value;
    let refused = changed.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let error = changed.try_apply(&5_u32).unwrap_err();
    assert!(
        matches!(
            error,
            ApplyError::MismatchedKinds { from_kind: ReflectKind::Opaque, to_kind }
                if to_kind == value.reflect_kind()
        ),
        "{error}"
    );
    assert_eq!(changed, value);
}

#[test]
fn other_types_are_refused() {
    refuses_other_types(BRICK.rgb);
    refuses_other_types(BRICK.linear_rgb);
    refuses_other_types(BRICK.hsl);
    refuses_other_types(BRICK.hsv);
    refuses_other_types(BRICK.hwb);
    refuses_other_types(BRICK.lab);
    refuses_other_types(BRICK.lch);
    refuses_other_types(BRICK.oklab);
    refuses_other_types(BRICK.oklch);
    refuses_other_types(BRICK.xyz);
    refuses_other_types(BRICK.okhsl);
    refuses_other_types(BRICK.okhsv);
    refuses_other_types(BRICK.okhwb);
    refuses_other_types(Color::WHITE);
    refuses_other_types(Chromaticity::D65);
    refuses_other_types(RgbPrimaries::BT709);
}

#[test]
fn primaries_are_reachable_by_path() {
    let primaries = RgbPrimaries::BT2020;
    // ITU-R BT.2020 puts green at (0.170, 0.797).
    assert_eq!(primaries.path::<f32>("green.x").unwrap(), &0.170);
    assert_eq!(primaries.path::<f32>("green.y").unwrap(), &0.797);
    let dynamic = primaries.to_dynamic_struct().unwrap();
    assert_eq!(RgbPrimaries::from_reflect(&dynamic), Some(primaries));
    let dynamic = Chromaticity::D60.to_dynamic_struct().unwrap();
    assert_eq!(
        Chromaticity::from_reflect(&dynamic),
        Some(Chromaticity::D60)
    );
}

#[test]
fn curve_samples_are_reachable_by_path() {
    let mut curve = ColorCurve::new([LinearRgba::RED, LinearRgba::BLUE]).unwrap();
    assert!(curve.set(Box::new(5_u32)).is_err());
    let sample = curve.path::<LinearRgba>("core.samples[1]").unwrap();
    assert_eq!(sample, &LinearRgba::BLUE);
}
