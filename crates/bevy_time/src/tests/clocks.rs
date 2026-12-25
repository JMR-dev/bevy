//! Tests of the fixed and the virtual clock, and of the system that advances all clocks.

use super::log_capture::messages_of;
use crate::{
    create_time_channels, time_system, Fixed, Moment, Real, Time, TimePlugin, TimeUpdateStrategy,
    TrySendError, Virtual,
};
use alloc::format;
use bevy_app::{App, FixedUpdate};
use bevy_ecs::{resource::Resource, system::ResMut, world::World};
use bevy_platform::{hash::FixedHasher, time::Instant};
use core::{hash::BuildHasher, time::Duration};
use std::panic::{catch_unwind, UnwindSafe};

const fn millis(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn panics<T>(function: impl FnOnce() -> T + UnwindSafe) -> bool {
    catch_unwind(function).is_err()
}

/// A world with everything that [`time_system`] needs.
fn world_with(strategy: TimeUpdateStrategy) -> World {
    let mut world = World::new();
    world.init_resource::<Time>();
    world.init_resource::<Time<Real>>();
    world.init_resource::<Time<Virtual>>();
    world.init_resource::<Time<Fixed>>();
    world.insert_resource(strategy);
    world
}

#[test]
fn fixed_clocks_start_with_their_timestep() {
    assert_eq!(
        Time::<Fixed>::from_duration(millis(30)).timestep(),
        millis(30)
    );
    assert_eq!(Time::<Fixed>::from_seconds(0.25).timestep(), millis(250));
    assert_eq!(Time::<Fixed>::from_hz(50.0).timestep(), millis(20));
    assert!(panics(|| Time::<Fixed>::from_duration(Duration::ZERO)));
    for invalid in [0.0, -0.0, -2.0, f64::NAN, f64::INFINITY] {
        assert!(panics(|| Time::<Fixed>::from_seconds(invalid)), "{invalid}");
        assert!(panics(|| Time::<Fixed>::from_hz(invalid)), "{invalid}");
    }
}

#[test]
fn overstep_can_be_discarded_down_to_zero() {
    let mut time = Time::<Fixed>::from_duration(millis(40));
    time.accumulate_overstep(millis(30));
    time.discard_overstep(millis(20));
    assert_eq!(time.overstep(), millis(10));
    assert_eq!(time.overstep_fraction(), 0.25);
    time.discard_overstep(millis(11));
    assert_eq!(time.overstep(), Duration::ZERO);
}

#[test]
fn virtual_clocks_refuse_impossible_settings() {
    assert_eq!(
        Time::<Virtual>::from_max_delta(millis(70)).max_delta(),
        millis(70)
    );
    assert!(panics(|| Time::<Virtual>::from_max_delta(Duration::ZERO)));
    for invalid in [-0.5, f32::NAN, f32::INFINITY] {
        assert!(
            panics(|| Time::<Virtual>::default().set_relative_speed(invalid)),
            "{invalid}"
        );
    }
}

#[test]
fn toggling_stops_and_resumes_the_virtual_clock() {
    let mut time = Time::<Virtual>::default();
    time.toggle();
    assert!(time.is_paused());
    time.toggle();
    assert!(!time.is_paused());
}

#[test]
fn a_clamped_step_is_logged_and_slows_the_clock_down() {
    let mut world = world_with(TimeUpdateStrategy::ManualDuration(millis(400)));
    world
        .resource_mut::<Time<Virtual>>()
        .set_relative_speed(1.5);
    let messages = messages_of(|| {
        // The first update only notes the time.
        world.run_system_cached(time_system).unwrap();
        world.run_system_cached(time_system).unwrap();
    });
    // 400 ms at a speed of 1.5 are 600 ms, of which the default allows 250 ms.
    assert_eq!(
        messages,
        ["DEBUG: delta time larger than maximum delta, clamping delta to 250ms and skipping 350ms"]
    );
    assert_eq!(world.resource::<Time<Real>>().delta(), millis(400));
    assert_eq!(world.resource::<Time>().delta(), millis(250));
    let time = world.resource::<Time<Virtual>>();
    assert_eq!(time.relative_speed(), 1.5);
    assert_eq!(time.effective_speed_f64(), 0.625);
    assert!(!time.was_paused());
}

#[test]
fn a_manual_instant_sets_the_clock() {
    let start = Instant::now();
    let mut world = world_with(TimeUpdateStrategy::ManualInstant(start));
    world.run_system_cached(time_system).unwrap();
    world.insert_resource(TimeUpdateStrategy::ManualInstant(start + millis(30)));
    world.run_system_cached(time_system).unwrap();
    assert_eq!(world.resource::<Time>().delta(), millis(30));
    // The clock stands still until the instant changes.
    world.run_system_cached(time_system).unwrap();
    assert_eq!(world.resource::<Time>().delta(), Duration::ZERO);
    assert_eq!(world.resource::<Time>().elapsed(), millis(30));
}

#[test]
fn a_number_of_fixed_timesteps_runs_the_fixed_loop_as_often() {
    #[derive(Resource, Default)]
    struct Runs(u32);

    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .init_resource::<Runs>()
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(3))
        .add_systems(FixedUpdate, |mut runs: ResMut<Runs>| runs.0 += 1);
    // The first update only notes the time.
    app.update();
    for _ in 0..4 {
        let before = app.world().resource::<Runs>().0;
        app.update();
        assert_eq!(app.world().resource::<Runs>().0 - before, 3);
    }
}

#[test]
fn time_from_the_render_world_comes_first() {
    let second = Instant::now();
    let first = second - millis(30);
    let (sender, receiver) = create_time_channels();
    let mut world = world_with(TimeUpdateStrategy::Automatic);

    let messages = messages_of(|| world.run_system_cached(time_system).unwrap());
    assert!(messages.is_empty(), "nothing is missing without a channel");
    world.insert_resource(Time::<Real>::default());
    world.insert_resource(receiver);
    let messages = messages_of(|| {
        // Nothing was sent yet, so this doesn't count as a missing time.
        world.run_system_cached(time_system).unwrap();
        world.insert_resource(Time::<Real>::default());
        for sent in [first, second] {
            sender.0.send(sent).unwrap();
            world.run_system_cached(time_system).unwrap();
        }
    });
    assert!(messages.is_empty(), "{messages:?}");
    assert_eq!(world.resource::<Time<Real>>().first_update(), Some(first));
    assert_eq!(world.resource::<Time<Real>>().delta(), millis(30));

    let messages = messages_of(|| world.run_system_cached(time_system).unwrap());
    let [message] = messages.as_slice() else {
        panic!("{messages:?}");
    };
    assert!(
        message.starts_with("WARN: time_system did not receive the time from the render world!"),
        "{message}"
    );
    assert!(world.resource::<Time<Real>>().last_update().unwrap() >= second);
}

#[test]
fn the_time_channel_holds_two_instants() {
    let (sender, receiver) = create_time_channels();
    let [first, second] = [Instant::now(), Instant::now() + millis(1)];
    sender.0.try_send(first).unwrap();
    sender.0.try_send(second).unwrap();
    assert_eq!(
        sender.0.try_send(second + millis(1)),
        Err(TrySendError::Full(second + millis(1)))
    );
    assert_eq!(receiver.0.try_recv(), Ok(first));
    assert_eq!(receiver.0.try_recv(), Ok(second));
}

fn moment(elapsed: Duration) -> Moment {
    let mut time = Time::<()>::default();
    time.advance_to(elapsed);
    time.capture()
}

#[test]
fn moments_measure_the_time_in_one_direction() {
    let [earlier, later] = [moment(millis(1_500)), moment(millis(4_000))];
    assert_eq!(later.duration_since(earlier), millis(2_500));
    assert_eq!(earlier.duration_since(later), Duration::ZERO);
    assert_eq!(later.checked_duration_since(earlier), Some(millis(2_500)));
    assert_eq!(earlier.checked_duration_since(later), None);
    assert_eq!(
        earlier.checked_duration_since(earlier),
        Some(Duration::ZERO)
    );
}

#[test]
fn moments_move_in_place() {
    let mut moved = moment(millis(1_500));
    moved += millis(700);
    assert_eq!(moved, moment(millis(2_200)));
    moved -= millis(900);
    assert_eq!(moved, moment(millis(1_300)));
}

#[test]
fn moments_keep_their_value_through_casts_and_clones() {
    let original = moment(millis(1_500));
    let real: Moment<Real> = original.cast();
    assert_eq!(real.into_duration(), millis(1_500));
    assert_eq!(Clone::clone(&original), original);
    assert_eq!(format!("{original:?}"), "Moment { elapsed: 1.5s }");

    let hash = |moment: Moment| FixedHasher.hash_one(moment);
    assert_eq!(hash(original), hash(moment(millis(1_500))));
    assert_ne!(hash(original), hash(moment(millis(1_501))));
}
