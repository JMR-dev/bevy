//! Keyboard, mouse and touchscreen.

use super::{app, frame, idle_frame, spawn};
use crate::{
    keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput},
    mouse::{
        AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton, MouseButtonInput, MouseMotion,
        MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel,
    },
    touch::{ForceTouch, Touch, TouchInput, TouchPhase, Touches},
    ButtonInput, ButtonState,
};
use bevy_app::App;
use bevy_ecs::{change_detection::DetectChanges, entity::Entity};
use bevy_math::Vec2;

/// The key that a French keyboard has where a US one has <kbd>Q</kbd>. It types an "a".
pub(super) fn french_a(state: ButtonState, window: Entity) -> KeyboardInput {
    KeyboardInput {
        key_code: KeyCode::KeyQ,
        logical_key: Key::Character("a".into()),
        state,
        text: None,
        repeat: false,
        window,
    }
}

/// Whether [`french_a`] was just pressed, is pressed, and was just released. Checks that its place
/// and its meaning agree.
fn state(app: &App) -> [bool; 3] {
    let places = app.world().resource::<ButtonInput<KeyCode>>();
    let place = KeyCode::KeyQ;
    let meanings = app.world().resource::<ButtonInput<Key>>();
    let meaning = || Key::Character("a".into());
    assert!(!places.pressed(KeyCode::KeyA));
    assert_eq!(places.pressed(place), meanings.pressed(meaning()));
    assert_eq!(places.just_pressed(place), meanings.just_pressed(meaning()));
    let released = meanings.just_released(meaning());
    assert_eq!(places.just_released(place), released);
    [
        places.just_pressed(place),
        places.pressed(place),
        places.just_released(place),
    ]
}

#[test]
fn no_key_stays_pressed_without_focus() {
    let mut app = app();
    let window = spawn(&mut app);
    frame(&mut app, [french_a(ButtonState::Pressed, window)]);
    frame(&mut app, [KeyboardFocusLost]);
    assert_eq!(state(&app), [false, false, true]);
    idle_frame(&mut app);
    assert_eq!(state(&app), [false; 3]);
}

/// `bevy_winit` reports the lost focus in the frame after, together with that frame's keys. A key
/// that was pressed since then is held.
#[test]
fn key_pressed_after_the_focus_came_back_stays_pressed() {
    let mut app = app();
    let window = spawn(&mut app);
    app.world_mut().write_message(KeyboardFocusLost);
    frame(&mut app, [french_a(ButtonState::Pressed, window)]);
    assert_eq!(state(&app), [true, true, false]);
    idle_frame(&mut app);
    assert_eq!(state(&app), [false, true, false]);
}

#[test]
fn key_is_known_by_its_place_and_by_its_meaning() {
    let mut app = app();
    let window = spawn(&mut app);
    frame(&mut app, [french_a(ButtonState::Pressed, window)]);
    assert_eq!(state(&app), [true, true, false]);
    idle_frame(&mut app);
    assert_eq!(state(&app), [false, true, false]);
    frame(&mut app, [french_a(ButtonState::Released, window)]);
    assert_eq!(state(&app), [false, false, true]);
    idle_frame(&mut app);
    assert_eq!(state(&app), [false; 3]);
}

#[test]
fn mouse_button_is_pressed_until_it_is_released() {
    let mut app = app();
    let window = spawn(&mut app);
    let event = |button, state| MouseButtonInput {
        button,
        state,
        window,
    };
    let back = MouseButton::Back;
    frame(&mut app, [event(back, ButtonState::Pressed)]);
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_pressed(back) && !buttons.pressed(MouseButton::Forward));
    frame(&mut app, [event(back, ButtonState::Released)]);
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_released(back) && !buttons.just_pressed(back));
}

#[test]
fn mouse_motion_adds_up_within_a_frame() {
    let mut app = app();
    let deltas = [Vec2::new(1.0, 2.0), Vec2::new(3.0, -5.0)];
    frame(&mut app, deltas.map(|delta| MouseMotion { delta }));
    let motion = *app.world().resource::<AccumulatedMouseMotion>();
    assert_eq!(motion.delta, Vec2::new(4.0, -3.0));
    idle_frame(&mut app);
    let motion = *app.world().resource::<AccumulatedMouseMotion>();
    assert_eq!(motion, AccumulatedMouseMotion::default());
}

#[test]
fn scrolling_adds_up_within_a_frame() {
    let mut app = app();
    let window = spawn(&mut app);
    let scroll = |x, y| MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x,
        y,
        window,
        phase: TouchPhase::Moved,
    };
    frame(&mut app, [scroll(1.0, 2.0), scroll(3.0, -5.0)]);
    let scrolled = *app.world().resource::<AccumulatedMouseScroll>();
    assert_eq!(scrolled.unit, MouseScrollUnit::Pixel);
    assert_eq!(scrolled.delta, Vec2::new(4.0, -3.0));
    idle_frame(&mut app);
    let scrolled = *app.world().resource::<AccumulatedMouseScroll>();
    assert_eq!(scrolled, AccumulatedMouseScroll::default());
}

/// A line has 100 pixels by default, says the documentation.
#[test]
fn scroll_distance_converts_between_lines_and_pixels() {
    let app = app();
    let mut ratio = *app.world().resource::<MouseScrollPixelsPerLine>();
    let scroll = |unit, x, y| AccumulatedMouseScroll {
        unit,
        delta: Vec2::new(x, y),
    };
    let lines = scroll(MouseScrollUnit::Line, 2.0, -3.0);
    let pixels = scroll(MouseScrollUnit::Pixel, 200.0, -300.0);
    assert_eq!(lines.to_pixels(&ratio), pixels);
    assert_eq!(pixels.to_lines(&ratio), lines);
    assert_eq!(lines.to_lines(&ratio), lines);
    assert_eq!(pixels.to_pixels(&ratio), pixels);

    *ratio = 50.0;
    assert_eq!(2.0 * ratio, 100.0);
    assert_eq!(200.0 / ratio, 4.0);
    assert_eq!(pixels.to_lines(&ratio).delta, Vec2::new(4.0, -6.0));
}

/// Finger 9 at a point, pressing as hard as the sum of its coordinates.
fn finger(window: Entity, phase: TouchPhase, x: f32, y: f32) -> TouchInput {
    TouchInput {
        phase,
        position: Vec2::new(x, y),
        window,
        force: Some(force(x, y)),
        id: 9,
    }
}

fn force(x: f32, y: f32) -> ForceTouch {
    ForceTouch::Normalized(f64::from(x + y))
}

pub(super) fn touch(app: &App) -> Touch {
    let touches = app.world().resource::<Touches>();
    *touches.get_pressed(9).unwrap()
}

#[test]
fn touch_remembers_where_it_started_and_was_last() {
    let mut app = app();
    let window = spawn(&mut app);
    let moved = |x, y| finger(window, TouchPhase::Moved, x, y);
    frame(&mut app, [finger(window, TouchPhase::Started, 1.0, 2.0)]);
    let started = touch(&app);
    assert_eq!(started.id(), 9);
    assert_eq!(started.delta(), Vec2::ZERO);
    assert_eq!(started.distance(), Vec2::ZERO);

    frame(&mut app, [moved(10.0, 20.0)]);
    frame(&mut app, [moved(11.0, 25.0), moved(13.0, 28.0)]);
    let last = touch(&app);
    assert_eq!(last.start_position(), Vec2::new(1.0, 2.0));
    assert_eq!(last.previous_position(), Vec2::new(10.0, 20.0));
    assert_eq!(last.position(), Vec2::new(13.0, 28.0));
    assert_eq!(last.start_force(), Some(force(1.0, 2.0)));
    assert_eq!(last.previous_force(), Some(force(10.0, 20.0)));
    assert_eq!(last.force(), Some(force(13.0, 28.0)));
    assert_eq!(last.delta(), Vec2::new(3.0, 8.0));
    assert_eq!(last.distance(), Vec2::new(12.0, 26.0));
}

/// A camera that turns with [`Touch::delta`] would go on turning otherwise.
#[test]
fn touch_that_rests_has_no_delta() {
    let mut app = app();
    let window = spawn(&mut app);
    frame(&mut app, [finger(window, TouchPhase::Started, 1.0, 2.0)]);
    frame(&mut app, [finger(window, TouchPhase::Moved, 10.0, 20.0)]);
    assert_eq!(touch(&app).delta(), Vec2::new(9.0, 18.0));
    idle_frame(&mut app);
    assert_eq!(touch(&app).delta(), Vec2::ZERO);
    assert_eq!(touch(&app).previous_force(), Some(force(10.0, 20.0)));

    let harder = TouchInput {
        force: Some(force(30.0, 40.0)),
        ..finger(window, TouchPhase::Moved, 10.0, 20.0)
    };
    frame(&mut app, [harder]);
    assert_eq!(touch(&app).previous_force(), Some(force(10.0, 20.0)));
    idle_frame(&mut app);
    assert_eq!(touch(&app).previous_force(), Some(force(30.0, 40.0)));

    let last_changed = |app: &App| app.world().resource_ref::<Touches>().last_changed();
    let before = last_changed(&app);
    idle_frame(&mut app);
    assert_eq!(last_changed(&app), before);
}

#[test]
fn touch_starts_and_ends_for_one_frame() {
    let mut app = app();
    let window = spawn(&mut app);
    let state = |app: &App| {
        let touches = app.world().resource::<Touches>();
        let any = [
            touches.any_just_pressed(),
            touches.any_just_released(),
            touches.any_just_canceled(),
        ];
        let counts = [
            touches.iter_just_pressed().count(),
            touches.iter_just_released().count(),
            touches.iter_just_canceled().count(),
        ];
        assert_eq!(counts, any.map(usize::from));
        any
    };
    let at = |phase| finger(window, phase, 1.0, 2.0);
    frame(&mut app, [at(TouchPhase::Started)]);
    assert_eq!(state(&app), [true, false, false]);
    frame(&mut app, [at(TouchPhase::Ended)]);
    assert_eq!(state(&app), [false, true, false]);
    frame(&mut app, [at(TouchPhase::Canceled)]);
    assert_eq!(state(&app), [false, false, true]);
    idle_frame(&mut app);
    assert_eq!(state(&app), [false; 3]);
}

/// The documentation promises the position of a touch that ended in its first frame too.
#[test]
fn first_position_is_known_even_if_the_touch_has_ended() {
    let mut app = app();
    let window = spawn(&mut app);
    let position = |app: &App| app.world().resource::<Touches>().first_pressed_position();
    let started = finger(window, TouchPhase::Started, 1.0, 2.0);
    let ended = finger(window, TouchPhase::Ended, 1.0, 2.0);
    assert_eq!(position(&app), None);
    frame(&mut app, [started, ended]);
    assert_eq!(position(&app), Some(Vec2::new(1.0, 2.0)));
    idle_frame(&mut app);
    assert_eq!(position(&app), None);
    let moved = finger(window, TouchPhase::Moved, 3.0, 4.0);
    frame(&mut app, [started, moved]);
    assert_eq!(position(&app), Some(Vec2::new(3.0, 4.0)));
}

#[test]
fn unknown_finger_neither_moves_nor_is_released() {
    let mut app = app();
    let window = spawn(&mut app);
    frame(&mut app, [finger(window, TouchPhase::Moved, 3.0, 4.0)]);
    let mut touches = app.world_mut().resource_mut::<Touches>();
    assert_eq!(touches.iter().count(), 0);
    touches.release(9);
    assert!(!touches.any_just_released());
}
