//! Reflection refuses values of another type, and clones and rebuilds moments.

use crate::{DelayedCommandQueue, Fixed, Moment, Real, Stopwatch, Time, Timer, TimerMode, Virtual};
use alloc::{boxed::Box, format};
use bevy_reflect::{ApplyError, FromReflect, PartialReflect, Reflect, ReflectKind};
use core::time::Duration;

/// Checks that a value of another type is handed back, and changes nothing.
#[track_caller]
fn refuses_other_types(mut value: impl Reflect) {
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
    assert_eq!(format!("{:?}", value.as_partial_reflect()), before);
}

#[test]
fn other_types_are_refused() {
    let queue = DelayedCommandQueue {
        submit_at: Duration::from_secs(3),
        queue: Default::default(),
    };
    refuses_other_types(queue);
    refuses_other_types(Fixed::default());
    refuses_other_types(Time::<Virtual>::default().capture());
    refuses_other_types(Real::default());
    refuses_other_types(Stopwatch::new());
    refuses_other_types(Time::<()>::default());
    refuses_other_types(Timer::default());
    refuses_other_types(TimerMode::Repeating);
    refuses_other_types(Virtual::default());
}

#[test]
fn moments_are_cloned_and_rebuilt() {
    let mut time = Time::<Virtual>::default();
    time.advance_by(Duration::from_millis(1_500));
    let moment = time.capture();
    let clone = moment.reflect_clone().unwrap();
    assert_eq!(clone.downcast_ref::<Moment<Virtual>>(), Some(&moment));
    let dynamic = moment.to_dynamic().unwrap();
    assert_eq!(Moment::from_reflect(&*dynamic), Some(moment));
}
