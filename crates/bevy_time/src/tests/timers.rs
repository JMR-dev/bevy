//! Tests of stopwatches, timers, the conditions that are made of them, and delayed commands.

use super::log_capture::messages_of;
use crate::{common_conditions::*, *};
use alloc::{string::String, vec::Vec};
use bevy_app::{App, AppExit};
use bevy_ecs::{
    component::Component,
    schedule::SystemCondition,
    system::{IntoSystem, System},
    world::World,
};
use core::time::Duration;

const SECOND: Duration = Duration::from_secs(1);

/// The clock that a condition should use.
#[derive(Clone, Copy)]
enum Clock {
    Default,
    Real,
}

/// What the condition says when its clock advances by 0.4 s each time. The other clock advances by
/// 10 s, so that a condition that uses the wrong one is true at once.
fn answers<M>(condition: impl SystemCondition<M>, clock: Clock) -> Vec<bool> {
    let (default_step, real_step) = match clock {
        Clock::Default => (SECOND * 2 / 5, SECOND * 10),
        Clock::Real => (SECOND * 10, SECOND * 2 / 5),
    };
    let mut world = World::new();
    world.init_resource::<Time>();
    let mut real = Time::<Real>::default();
    // The first update only notes the time.
    real.update_with_duration(Duration::ZERO);
    world.insert_resource(real);

    let mut condition = IntoSystem::into_system(condition);
    condition.initialize(&mut world);
    (0..8)
        .map(|_| {
            world.resource_mut::<Time>().advance_by(default_step);
            world
                .resource_mut::<Time<Real>>()
                .update_with_duration(real_step);
            condition.run((), &mut world).unwrap()
        })
        .collect()
}

#[test]
fn timers_repeat() {
    // 1.2 s, 2.0 s and 3.2 s are the first multiples of 0.4 s after each whole second.
    let expected = [false, false, true, false, true, false, false, true];
    assert_eq!(answers(on_timer(SECOND), Clock::Default), expected);
    assert_eq!(answers(on_real_timer(SECOND), Clock::Real), expected);
}

#[test]
fn delays_end_once() {
    let expected = [false, false, true, false, false, false, false, false];
    assert_eq!(answers(once_after_delay(SECOND), Clock::Default), expected);
    assert_eq!(
        answers(once_after_real_delay(SECOND), Clock::Real),
        expected
    );
}

#[test]
fn delays_stay_over() {
    let expected = [false, false, true, true, true, true, true, true];
    let default = answers(repeating_after_delay(SECOND), Clock::Default);
    assert_eq!(default, expected);
    let real = answers(repeating_after_real_delay(SECOND), Clock::Real);
    assert_eq!(real, expected);
}

#[test]
fn paused_follows_the_virtual_clock() {
    let mut world = World::new();
    world.init_resource::<Time<Virtual>>();
    assert!(!world.run_system_cached(paused).unwrap());
    world.resource_mut::<Time<Virtual>>().pause();
    assert!(world.run_system_cached(paused).unwrap());
}

#[test]
fn stopwatches_only_run_while_they_are_not_paused() {
    let mut stopwatch = Stopwatch::new();
    assert_eq!(stopwatch.elapsed(), Duration::ZERO);
    assert!(!stopwatch.is_paused());
    stopwatch.tick(SECOND * 3);
    stopwatch.pause();
    stopwatch.tick(SECOND * 5);
    assert_eq!(stopwatch.elapsed(), SECOND * 3);
    stopwatch.unpause();
    stopwatch.tick(SECOND * 7);
    assert_eq!(stopwatch.elapsed(), SECOND * 10);
}

#[test]
fn a_finished_timer_starts_over_when_it_becomes_repeating() {
    let mut timer = Timer::new(SECOND * 3, TimerMode::Once);
    timer.tick(SECOND * 4);
    timer.set_mode(TimerMode::Repeating);
    assert_eq!(timer.mode(), TimerMode::Repeating);
    assert_eq!(timer.elapsed(), Duration::ZERO);
    assert!(timer.is_finished(), "it finished in this tick");

    let mut timer = Timer::new(SECOND * 3, TimerMode::Once);
    timer.tick(SECOND * 4);
    timer.tick(SECOND);
    timer.set_mode(TimerMode::Repeating);
    assert_eq!(timer.elapsed(), Duration::ZERO);
    assert!(!timer.is_finished(), "it finished in an earlier tick");
}

#[test]
fn a_running_timer_goes_on_in_its_new_mode() {
    let mut timer = Timer::new(SECOND * 3, TimerMode::Once);
    timer.tick(SECOND * 2);
    timer.set_mode(TimerMode::Repeating);
    assert_eq!(timer.elapsed(), SECOND * 2);
    timer.tick(SECOND * 2);
    assert!(timer.just_finished());
    assert_eq!(timer.elapsed(), SECOND);

    timer.tick(SECOND / 2);
    timer.set_mode(TimerMode::Once);
    assert_eq!(timer.mode(), TimerMode::Once);
    assert_eq!(timer.elapsed(), SECOND * 3 / 2);
    timer.tick(SECOND * 9);
    assert_eq!(timer.elapsed(), SECOND * 3);
}

#[derive(Component)]
struct Delayed;

/// An app that waits for a delayed command.
fn waiting_app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin);
    let world = app.world_mut();
    world.commands().delayed().secs(5.0).spawn(Delayed);
    world.flush();
    app
}

fn warnings_of(function: impl FnOnce()) -> Vec<String> {
    let mut messages = messages_of(function);
    messages.retain(|message| message.starts_with("WARN"));
    messages
}

#[test]
fn delayed_commands_are_dropped_silently_on_exit() {
    let messages = warnings_of(|| {
        let mut app = waiting_app();
        app.update();
        app.world_mut().write_message(AppExit::Success);
        app.update();
    });
    assert!(messages.is_empty(), "{messages:?}");

    let messages = warnings_of(|| waiting_app().update());
    let [message] = messages.as_slice() else {
        panic!("{messages:?}");
    };
    assert!(message.contains("un-applied commands"), "{message}");
}
