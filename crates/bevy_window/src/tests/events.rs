//! Each [`WindowEvent`] arrives as the message that it wraps.

use crate::{
    AppLifecycle, CursorEntered, CursorLeft, CursorMoved, ExitCondition, FileDragAndDrop, Ime,
    RawCursorMoved, RequestRedraw, Window, WindowBackendScaleFactorChanged, WindowCloseRequested,
    WindowCreated, WindowDestroyed, WindowEvent, WindowFocused, WindowMoved, WindowOccluded,
    WindowPlugin, WindowResized, WindowScaleFactorChanged, WindowTheme, WindowThemeChanged,
};
use alloc::vec::Vec;
use bevy_app::App;
use bevy_ecs::{
    entity::Entity,
    message::{Message, Messages},
};
use bevy_input::{
    gestures::{DoubleTapGesture, PanGesture, PinchGesture, RotationGesture},
    keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput},
    mouse::{MouseButton, MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
    touch::{TouchInput, TouchPhase},
    ButtonInput, ButtonState, InputPlugin,
};
use bevy_math::{DVec2, IVec2, Vec2};
use core::fmt::Debug;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        InputPlugin,
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        },
    ));
    app
}

/// The messages of one type that a frame produces from the event.
fn messages_from<M: Message + Clone>(app: &mut App, event: impl Into<WindowEvent>) -> Vec<M> {
    app.world_mut().write_message::<WindowEvent>(event.into());
    app.update();
    let messages = app.world().resource::<Messages<M>>();
    messages.iter_current_update_messages().cloned().collect()
}

#[track_caller]
fn check_arrives<M>(message: impl FnOnce(Entity) -> M)
where
    M: Message + Into<WindowEvent> + Clone + Debug + PartialEq,
{
    let mut app = app();
    let message = message(app.world_mut().spawn(Window::default()).id());
    assert_eq!(messages_from::<M>(&mut app, message.clone()), [message]);
    app.update();
    let messages = app.world().resource::<Messages<M>>();
    assert_eq!(messages.iter_current_update_messages().count(), 0);
}

#[test]
fn window_events_arrive_as_messages() {
    check_arrives(|_| AppLifecycle::WillSuspend);
    check_arrives(|window| CursorEntered { window });
    check_arrives(|window| CursorLeft { window });
    check_arrives(|window| FileDragAndDrop::HoveredFile {
        window,
        path_buf: "folder/file.txt".into(),
    });
    check_arrives(|window| Ime::Commit {
        window,
        value: "é".into(),
    });
    check_arrives(|_| RequestRedraw);
    check_arrives(|window| WindowBackendScaleFactorChanged {
        window,
        scale_factor: 1.5,
    });
    check_arrives(|window| WindowCloseRequested { window });
    check_arrives(|window| WindowCreated { window });
    check_arrives(|window| WindowDestroyed { window });
    check_arrives(|window| WindowFocused {
        window,
        focused: true,
    });
    check_arrives(|window| WindowMoved {
        window,
        position: IVec2::new(-3, 4),
    });
    check_arrives(|window| WindowOccluded {
        window,
        occluded: true,
    });
    check_arrives(|window| WindowResized {
        window,
        width: 640.0,
        height: 480.0,
    });
    check_arrives(|window| WindowScaleFactorChanged {
        window,
        scale_factor: 2.5,
    });
    check_arrives(|window| WindowThemeChanged {
        window,
        theme: WindowTheme::Dark,
    });
}

#[test]
fn input_events_arrive_as_messages() {
    check_arrives(|window| MouseButtonInput {
        button: MouseButton::Back,
        state: ButtonState::Pressed,
        window,
    });
    check_arrives(|_| MouseMotion {
        delta: Vec2::new(1.0, -2.0),
    });
    check_arrives(|window| MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 3.0,
        y: -4.0,
        window,
        phase: TouchPhase::Moved,
    });
    check_arrives(|_| PinchGesture(0.25));
    check_arrives(|_| RotationGesture(-0.5));
    check_arrives(|_| DoubleTapGesture);
    check_arrives(|_| PanGesture(Vec2::new(5.0, 6.0)));
    check_arrives(|window| TouchInput {
        phase: TouchPhase::Started,
        position: Vec2::new(7.0, 8.0),
        window,
        force: None,
        id: 9,
    });
    check_arrives(|window| KeyboardInput {
        key_code: KeyCode::KeyQ,
        logical_key: Key::Character("a".into()),
        state: ButtonState::Released,
        text: None,
        repeat: false,
        window,
    });
    check_arrives(|_| KeyboardFocusLost);
}

/// The input systems need the split messages, or a key would only count a frame later.
#[test]
fn key_counts_in_the_frame_of_its_window_event() {
    let mut app = app();
    let window = app.world_mut().spawn(Window::default()).id();
    let event = KeyboardInput {
        key_code: KeyCode::KeyQ,
        logical_key: Key::Character("a".into()),
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    };
    messages_from::<KeyboardInput>(&mut app, event);
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(keys.just_pressed(KeyCode::KeyQ));
}

fn move_cursor(app: &mut App, window: Entity, x: f64, y: f64) -> Vec<CursorMoved> {
    let event = RawCursorMoved {
        window,
        physical_position: DVec2::new(x, y),
    };
    messages_from(app, event)
}

/// A physical pixel is half a logical one here.
#[test]
fn cursor_moves_in_logical_pixels() {
    let mut app = app();
    let mut component = Window::default();
    component.resolution.set_scale_factor(2.0);
    let window = app.world_mut().spawn(component).id();
    let moved = |position, delta| {
        [CursorMoved {
            window,
            position,
            delta,
        }]
    };

    let first = move_cursor(&mut app, window, 30.0, 50.0);
    assert_eq!(first, moved(Vec2::new(15.0, 25.0), None));
    let second = move_cursor(&mut app, window, 40.0, 20.0);
    let delta = Some(Vec2::new(5.0, -15.0));
    assert_eq!(second, moved(Vec2::new(20.0, 10.0), delta));
    let position = app.world().get::<Window>(window).unwrap().cursor_position();
    assert_eq!(position, Some(Vec2::new(20.0, 10.0)));

    let left = messages_from::<CursorLeft>(&mut app, CursorLeft { window });
    assert_eq!(left, [CursorLeft { window }]);
    let position = app.world().get::<Window>(window).unwrap().cursor_position();
    assert_eq!(position, None);
    let back = move_cursor(&mut app, window, 60.0, 80.0);
    assert_eq!(back, moved(Vec2::new(30.0, 40.0), None));
}

#[test]
fn cursor_can_leave_but_not_move_over_a_window_that_is_gone() {
    let mut app = app();
    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().despawn(window);
    assert_eq!(move_cursor(&mut app, window, 30.0, 50.0), []);
    let left = messages_from::<CursorLeft>(&mut app, CursorLeft { window });
    assert_eq!(left, [CursorLeft { window }]);
}

/// The documentation of the variants says that an app has another frame to react to while it's
/// about to be suspended or resumed.
#[test]
fn app_updates_unless_it_is_idle_or_suspended() {
    assert!(AppLifecycle::Running.is_active());
    assert!(AppLifecycle::WillSuspend.is_active());
    assert!(AppLifecycle::WillResume.is_active());
    assert!(!AppLifecycle::Idle.is_active());
    assert!(!AppLifecycle::Suspended.is_active());
}
