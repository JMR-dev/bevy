//! Reflection refuses values of another type.

use super::SAMPLE;
use crate::{components::GlobalTransform, StaticTransformOptimizations};
use alloc::{boxed::Box, format};
use bevy_reflect::{ApplyError, Reflect, ReflectKind};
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
