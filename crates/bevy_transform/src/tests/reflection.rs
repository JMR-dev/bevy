//! Reflection refuses values of another type, and reaches the parts under their names.

use super::SAMPLE;
use crate::{components::GlobalTransform, components::Transform, StaticTransformOptimizations};
use alloc::{boxed::Box, format};
use bevy_math::Vec3;
use bevy_reflect::{ApplyError, FromReflect, GetPath, PartialReflect, Reflect, ReflectKind};
use core::fmt::Debug;

/// Checks that a value of another type is handed back, and changes nothing.
#[track_caller]
fn refuses_other_types<T: Reflect + Copy + Debug + PartialEq>(value: T) {
    let mut changed = value;
    let refused = changed.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let error = changed.try_apply(&5_u32).unwrap_err();
    let expected = ApplyError::MismatchedKinds {
        from_kind: ReflectKind::Opaque,
        to_kind: value.reflect_kind(),
    };
    assert_eq!(format!("{error}"), format!("{expected}"));
    assert_eq!(changed, value);
}

#[test]
fn other_types_are_refused() {
    refuses_other_types(SAMPLE);
    refuses_other_types(GlobalTransform::from(SAMPLE));
    refuses_other_types(StaticTransformOptimizations::Disabled);
}

#[test]
fn parts_are_reachable_by_path() {
    assert_eq!(
        SAMPLE.path::<Vec3>("translation").unwrap(),
        &SAMPLE.translation
    );
    assert_eq!(SAMPLE.path::<f32>("scale.y").unwrap(), &3.0);
    let global = GlobalTransform::from(SAMPLE);
    assert_eq!(global.path::<f32>("0.translation.z").unwrap(), &13.0);
}

#[test]
fn transforms_are_rebuilt_from_dynamic_values() {
    let dynamic = SAMPLE.to_dynamic().unwrap();
    assert_eq!(Transform::from_reflect(&*dynamic), Some(SAMPLE));
    let global = GlobalTransform::from(SAMPLE);
    let dynamic = global.to_dynamic().unwrap();
    assert_eq!(GlobalTransform::from_reflect(&*dynamic), Some(global));
}
