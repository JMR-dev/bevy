//! Reflection refuses values of another type, and rebuilds a value from a dynamic one.

use crate::{
    AspectRatio, CompassOctant, CompassQuadrant, Dir2, Dir3, Dir3A, Dir4, FloatOrd, IRect,
    Isometry2d, Isometry3d, Quat, Rect, Rot2, Sum, URect, Vec2, Vec3, WithDerivative,
    WithTwoDerivatives,
};
use alloc::{boxed::Box, format};
use bevy_reflect::{ApplyError, FromReflect, Reflect, ReflectKind};

/// Checks that a value of another type is handed back and changes nothing, and that the dynamic
/// version of the value holds all of it.
#[track_caller]
fn check_reflection<T: FromReflect + Reflect>(mut value: T) {
    let before = format!("{:?}", value.as_partial_reflect());
    let refused = value.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let to_kind = value.reflect_kind();
    let error = value.try_apply(&5_u32).unwrap_err();
    let expected = ApplyError::MismatchedKinds {
        from_kind: ReflectKind::Opaque,
        to_kind,
    };
    assert_eq!(format!("{error}"), format!("{expected}"));

    let rebuilt = T::from_reflect(&*value.to_dynamic().unwrap()).unwrap();
    assert_eq!(format!("{:?}", rebuilt.as_partial_reflect()), before);
    assert_eq!(format!("{:?}", value.as_partial_reflect()), before);
}

#[test]
fn every_type_is_reflected() {
    check_reflection(AspectRatio::ULTRAWIDE);
    check_reflection(CompassOctant::SouthWest);
    check_reflection(CompassQuadrant::West);
    check_reflection(Dir2::NORTH_WEST);
    check_reflection(Dir3::from_xyz(1.0, 2.0, 3.0).unwrap());
    check_reflection(Dir3A::from_xyz(1.0, 2.0, 3.0).unwrap());
    check_reflection(Dir4::from_xyzw(1.0, 2.0, 3.0, 4.0).unwrap());
    check_reflection(FloatOrd(1.5));
    check_reflection(IRect::new(-1, 2, 3, 4));
    check_reflection(Isometry2d::new(Vec2::new(1.0, 2.0), Rot2::degrees(30.0)));
    let rotation = Quat::from_rotation_y(1.0);
    check_reflection(Isometry3d::new(Vec3::new(1.0, 2.0, 3.0), rotation));
    check_reflection(Rect::new(1.0, 2.0, 3.0, 4.0));
    check_reflection(Rot2::degrees(30.0));
    check_reflection(Sum(Vec2::new(1.0, 2.0), 3.0_f32));
    check_reflection(URect::new(1, 2, 3, 4));
    check_reflection(WithDerivative {
        value: Vec2::new(1.0, 2.0),
        derivative: Vec2::new(3.0, 4.0),
    });
    check_reflection(WithTwoDerivatives {
        value: Vec2::new(1.0, 2.0),
        derivative: Vec2::new(3.0, 4.0),
        second_derivative: Vec2::new(5.0, 6.0),
    });
}
