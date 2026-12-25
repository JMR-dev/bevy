//! Reflection refuses values of another type, and reaches the fields under their names.

use crate::{DelayedCommandQueue, Fixed, Real, Stopwatch, Time, Timer, TimerMode, Virtual};
use alloc::{boxed::Box, format};
use bevy_reflect::{ApplyError, GetPath, Reflect, ReflectKind};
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
    refuses_other_types(Real::default());
    refuses_other_types(Stopwatch::new());
    refuses_other_types(Time::<()>::default());
    refuses_other_types(Timer::default());
    refuses_other_types(TimerMode::Repeating);
    refuses_other_types(Virtual::default());
}

#[test]
fn fields_are_reachable_by_path() {
    let mut timer = Timer::from_seconds(3.0, TimerMode::Repeating);
    timer.tick(Duration::from_secs(8));
    let elapsed = timer.path::<Duration>("stopwatch.elapsed").unwrap();
    assert_eq!(*elapsed, Duration::from_secs(2));
    assert_eq!(*timer.path::<u32>("times_finished_this_tick").unwrap(), 2);

    let time = Time::<Fixed>::from_seconds(0.5);
    let timestep = time.path::<Duration>("context.timestep").unwrap();
    assert_eq!(*timestep, Duration::from_millis(500));
}
