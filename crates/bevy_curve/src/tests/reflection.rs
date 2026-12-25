//! Reflection rebuilds curves from dynamic values, refuses other types, and names types by path.

use super::ivl;
use crate::{
    cores::{ChunkedUnevenCore, InterpolationDatum},
    derivatives::{CurveWithDerivative, CurveWithTwoDerivatives},
    ConstantCurve, CubicBSpline, CubicBezier, CubicBezierEasing, CubicCardinalSpline,
    CubicGenerator, CubicHermite, CubicNurbs, CurveExt, CurveResampleExt, EaseFunction,
    EasingCurve, EvenCore, FunctionCurve, JumpAt, LinearSpline, RationalCurve, UnevenCore,
};
use alloc::{boxed::Box, format, string::String};
use bevy_math::{vec2, Vec2};
use bevy_reflect::{ApplyError, FromReflect, Reflect, ReflectKind, TypePath};
use core::{any::type_name, fmt::Debug};

type Function = fn(f32) -> Vec2;
type Interpolation = fn(&Vec2, &Vec2, f32) -> Vec2;

fn spiral() -> FunctionCurve<Vec2, Function> {
    FunctionCurve::new(ivl(1.0, 3.0), |t| vec2(t, t * t))
}

/// Checks that a value of another type is handed back, and changes nothing.
#[track_caller]
fn refuses_other_types<T: Reflect + Debug>(mut value: T) {
    let before = format!("{value:?}");
    let refused = value.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let error = value.try_apply(&5_u32).unwrap_err();
    assert!(
        matches!(
            error,
            ApplyError::MismatchedKinds { from_kind: ReflectKind::Opaque, to_kind }
                if to_kind == value.reflect_kind()
        ),
        "{error}"
    );
    assert_eq!(format!("{value:?}"), before);
}

/// Checks that a dynamic copy still has all that is needed to build the value again.
#[track_caller]
fn survives_reflection<T: Reflect + FromReflect + Debug>(value: T) {
    let dynamic = value.to_dynamic().unwrap();
    let rebuilt = T::from_reflect(&*dynamic).unwrap();
    assert_eq!(format!("{rebuilt:?}"), format!("{value:?}"));
    refuses_other_types(value);
}

#[test]
fn adaptors_survive_reflection() {
    let constant = |start, end| ConstantCurve::new(ivl(start, end), start);
    let curve = || constant(1.0, 3.0);
    survives_reflection(curve());
    survives_reflection(ivl(-2.0, 5.0));
    survives_reflection(curve().reparametrize_linear(ivl(4.0, 9.0)).unwrap());
    survives_reflection(curve().reparametrize_by_curve(constant(2.0, 7.0)));
    survives_reflection(curve().graph());
    survives_reflection(curve().zip(constant(2.0, 7.0)).unwrap());
    survives_reflection(curve().chain(constant(2.0, 7.0)).unwrap());
    survives_reflection(curve().reverse().unwrap());
    survives_reflection(curve().repeat(4).unwrap());
    survives_reflection(curve().forever().unwrap());
    survives_reflection(curve().ping_pong().unwrap());
    survives_reflection(curve().chain_continue(constant(2.0, 7.0)).unwrap());
    survives_reflection(curve().with_derivative());
    survives_reflection(curve().with_two_derivatives());
}

#[test]
fn samples_and_easings_survive_reflection() {
    survives_reflection(InterpolationDatum::Between(1.0, 2.0, 0.25));
    survives_reflection(EvenCore::new(ivl(1.0, 3.0), [4.0, 5.0]).unwrap());
    survives_reflection(UnevenCore::new([(1.0, 4.0), (3.0, 5.0)]).unwrap());
    survives_reflection(ChunkedUnevenCore::new([1.0, 3.0], [4.0, 5.0], 1).unwrap());
    survives_reflection(spiral().resample_auto(3).unwrap());
    survives_reflection(spiral().resample_uneven_auto([1.0, 1.5, 3.0]).unwrap());
    survives_reflection(JumpAt::Both);
    survives_reflection(EaseFunction::Steps(4, JumpAt::Start));
    survives_reflection(EasingCurve::new(2.0, 5.0, EaseFunction::Elastic(20.0)));
}

#[test]
fn splines_survive_reflection() {
    let points = [
        vec2(1.0, 2.0),
        vec2(3.0, 5.0),
        vec2(4.0, -1.0),
        vec2(0.0, 7.0),
    ];
    let weights = [1.0, 2.0, 3.0, 4.0];
    survives_reflection(CubicBezier::new([points]));
    survives_reflection(CubicHermite::new(points, points));
    survives_reflection(CubicCardinalSpline::new(0.3, points));
    survives_reflection(CubicBSpline::new(points));
    survives_reflection(CubicNurbs::new(points, Some(weights), None::<[f32; 8]>).unwrap());
    survives_reflection(LinearSpline::new(points));
    survives_reflection(CubicBezierEasing::EASE_IN);
    let curve = CubicBezier::new([points]).to_curve().unwrap();
    let rational = RationalCurve::from(curve.clone());
    survives_reflection(curve.segments()[0]);
    survives_reflection(rational.segments()[0]);
    survives_reflection(curve);
    survives_reflection(rational);
}

/// Checks a type with a function in it. `parameters` are the generic ones, in the long and the
/// short form.
#[track_caller]
fn check_type<T: Reflect + TypePath + Debug>(
    value: T,
    [module, name]: [&str; 2],
    [parameters, short_parameters]: [String; 2],
) {
    let module = format!("bevy_curve::{module}");
    assert_eq!(T::type_path(), format!("{module}::{name}<{parameters}>"));
    assert_eq!(T::short_type_path(), format!("{name}<{short_parameters}>"));
    assert_eq!(T::type_ident(), Some(name));
    assert_eq!(T::crate_name(), Some("bevy_curve"));
    assert_eq!(T::module_path(), Some(&*module));
    let debug = format!("{value:?}");
    assert!(debug.starts_with(&format!("{name} {{ ")), "{debug}");
    refuses_other_types(value);
}

#[test]
fn adaptors_with_functions_have_names() {
    let function = type_name::<Function>();
    check_type(
        spiral(),
        ["adaptors", "FunctionCurve"],
        ["glam::Vec2", "Vec2"].map(|point| format!("{point},{function}")),
    );
    let base = [
        format!("bevy_curve::adaptors::FunctionCurve<glam::Vec2,{function}>"),
        format!("FunctionCurve<Vec2,{function}>"),
    ];

    let length: fn(Vec2) -> f32 = Vec2::length;
    let map = type_name::<fn(Vec2) -> f32>();
    check_type(
        spiral().map(length),
        ["adaptors", "MapCurve"],
        [
            format!("glam::Vec2,f32,{},{map}", base[0]),
            format!("Vec2,f32,{},{map}", base[1]),
        ],
    );

    let halve: fn(f32) -> f32 = |t| t / 2.0;
    let reparametrize = type_name::<fn(f32) -> f32>();
    check_type(
        spiral().reparametrize(ivl(2.0, 6.0), halve),
        ["adaptors", "ReparamCurve"],
        [
            format!("glam::Vec2,{},{reparametrize}", base[0]),
            format!("Vec2,{},{reparametrize}", base[1]),
        ],
    );
}

#[test]
fn samples_with_functions_have_names() {
    let nearest: Interpolation = |x, y, t| if t < 0.5 { *x } else { *y };
    let interpolation = type_name::<Interpolation>();
    let parameters = || ["glam::Vec2", "Vec2"].map(|point| format!("{point},{interpolation}"));
    let even = spiral().resample(2, nearest).unwrap();
    check_type(even, ["sample_curves", "SampleCurve"], parameters());
    let uneven = spiral().resample_uneven([1.0, 3.0], nearest).unwrap();
    check_type(uneven, ["sample_curves", "UnevenSampleCurve"], parameters());
}

#[test]
fn debug_output_names_the_function() {
    let halve: fn(f32) -> f32 = |t| t / 2.0;
    let base = ConstantCurve::new(ivl(1.0, 3.0), 5);
    let curve = base.reparametrize(ivl(2.0, 6.0), halve);
    let expected = format!(
        "ReparamCurve {{ domain: {:?}, base: {base:?}, f: {:?} }}",
        ivl(2.0, 6.0),
        type_name::<fn(f32) -> f32>()
    );
    assert_eq!(format!("{curve:?}"), expected);
}
