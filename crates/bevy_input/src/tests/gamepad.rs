use super::{app, frame, idle_frame, spawn};
use crate::{gamepad::*, ButtonState};
use alloc::vec::Vec;
use bevy_app::App;
use bevy_ecs::{entity::Entity, message::Messages, name::Name};
use bevy_math::Vec2;
use bevy_platform::collections::HashSet;
use core::time::Duration;
use GamepadButton::{DPadDown, DPadLeft, DPadRight, DPadUp, East, North, South, West};

fn connect(app: &mut App) -> Entity {
    let gamepad = spawn(app);
    // The ids of Sony's DualSense, from the list at http://www.linux-usb.org/usb.ids.
    let connection = GamepadConnection::Connected {
        name: "DualSense".into(),
        vendor_id: Some(0x054c),
        product_id: Some(0x0ce6),
    };
    frame(app, [GamepadConnectionEvent::new(gamepad, connection)]);
    gamepad
}

fn button(gamepad: Entity, button: GamepadButton, value: f32) -> RawGamepadEvent {
    RawGamepadButtonChangedEvent::new(gamepad, button, value).into()
}

fn axis(gamepad: Entity, axis: GamepadAxis, value: f32) -> RawGamepadEvent {
    RawGamepadAxisChangedEvent::new(gamepad, axis, value).into()
}

/// The events about gamepads that arrived in the last frame, in their order.
fn events(app: &App) -> Vec<GamepadEvent> {
    let messages = app.world().resource::<Messages<GamepadEvent>>();
    messages.iter_current_update_messages().cloned().collect()
}

fn set<const N: usize>(buttons: [GamepadButton; N]) -> HashSet<GamepadButton> {
    HashSet::from(buttons)
}

#[test]
fn connected_gamepad_says_what_it_is() {
    let mut app = app();
    let entity = connect(&mut app);
    let gamepad = app.world().entity(entity);
    assert_eq!(gamepad.get::<Name>().unwrap().as_str(), "DualSense");
    let gamepad = gamepad.get::<Gamepad>().unwrap();
    assert_eq!(gamepad.vendor_id(), Some(0x054c));
    assert_eq!(gamepad.product_id(), Some(0x0ce6));
}

#[test]
fn event_says_whether_the_gamepad_is_connected() {
    let mut app = app();
    let gamepad = connect(&mut app);
    let event = GamepadConnectionEvent::new(gamepad, GamepadConnection::Disconnected);
    assert!(event.disconnected() && !event.connected());
    frame(&mut app, [event.clone()]);
    assert!(!app.world().entity(gamepad).contains::<Gamepad>());
    assert!(app.world().entity(gamepad).contains::<GamepadSettings>());

    // The raw event only passes on the change, in order with the others.
    frame(&mut app, [RawGamepadEvent::from(event.clone())]);
    assert_eq!(events(&app), [GamepadEvent::Connection(event)]);
}

#[test]
fn gamepad_that_is_gone_is_ignored() {
    let mut app = app();
    let gone = connect(&mut app);
    app.world_mut().despawn(gone);
    let stick = GamepadAxis::LeftStickX;
    frame(&mut app, [button(gone, South, 1.0), axis(gone, stick, 1.0)]);
    assert_eq!(events(&app), []);
    for connection in [
        GamepadConnection::Disconnected,
        GamepadConnection::Connected {
            name: "gone".into(),
            vendor_id: None,
            product_id: None,
        },
    ] {
        frame(&mut app, [GamepadConnectionEvent::new(gone, connection)]);
        assert!(app.world().get_entity(gone).is_err());
    }
}

#[test]
fn sticks_and_directional_pad_are_vectors() {
    let mut app = app();
    let gamepad = connect(&mut app);
    frame(
        &mut app,
        [
            axis(gamepad, GamepadAxis::LeftStickX, 0.25),
            axis(gamepad, GamepadAxis::LeftStickY, -0.5),
            axis(gamepad, GamepadAxis::RightStickX, -0.75),
            axis(gamepad, GamepadAxis::RightStickY, 1.5),
            button(gamepad, DPadLeft, 0.25),
            button(gamepad, DPadRight, 0.75),
            button(gamepad, DPadUp, 0.125),
            button(gamepad, DPadDown, 0.5),
        ],
    );
    let gamepad = app.world().get::<Gamepad>(gamepad).unwrap();
    assert_eq!(gamepad.left_stick(), Vec2::new(0.25, -0.5));
    assert_eq!(gamepad.right_stick(), Vec2::new(-0.75, 1.0));
    assert_eq!(gamepad.get_unclamped(GamepadAxis::RightStickY), Some(1.5));
    // Right and up are positive.
    assert_eq!(gamepad.dpad(), Vec2::new(0.5, -0.375));
}

#[test]
fn buttons_are_asked_for_alone_and_together() {
    let mut app = app();
    let entity = connect(&mut app);
    frame(
        &mut app,
        [South, East, North].map(|pressed| button(entity, pressed, 1.0)),
    );
    frame(
        &mut app,
        [button(entity, South, 0.0), button(entity, West, 1.0)],
    );
    let gamepad = app.world().get::<Gamepad>(entity).unwrap();
    assert!(gamepad.any_pressed([South, East]) && !gamepad.any_pressed([South]));
    assert!(gamepad.all_pressed([North, East, West]) && !gamepad.all_pressed([South, East]));
    assert!(gamepad.any_just_pressed([East, West]) && !gamepad.any_just_pressed([East]));
    assert!(gamepad.all_just_pressed([West]) && !gamepad.all_just_pressed([East, West]));
    assert!(gamepad.any_just_released([South, East]) && !gamepad.any_just_released([East]));
    assert!(gamepad.all_just_released([South]) && !gamepad.all_just_released([South, East]));

    let pressed: HashSet<_> = gamepad.get_pressed().copied().collect();
    assert_eq!(pressed, set([East, North, West]));
    let just_pressed: HashSet<_> = gamepad.get_just_pressed().copied().collect();
    assert_eq!(just_pressed, set([West]));
    let just_released: HashSet<_> = gamepad.get_just_released().copied().collect();
    assert_eq!(just_released, set([South]));
}

#[test]
fn new_gamepad_has_all_standard_axes_and_buttons_at_rest() {
    let mut gamepad = Gamepad::default();
    let inputs: HashSet<_> = gamepad.get_analog_axes().copied().collect();
    let buttons = GamepadButton::all().map(GamepadInput::from);
    let axes = GamepadAxis::all().map(GamepadInput::from);
    assert_eq!(inputs, buttons.into_iter().chain(axes).collect());
    assert!(inputs.iter().all(|input| gamepad.get(*input) == Some(0.0)));

    gamepad.digital_mut().press(South);
    gamepad.analog_mut().set(GamepadAxis::LeftZ, 0.5);
    assert!(gamepad.digital().pressed(South) && gamepad.pressed(South));
    assert_eq!(gamepad.analog().get(GamepadAxis::LeftZ), Some(0.5));
}

/// Unlike the standard ones, other axes and buttons have no value before their first event.
#[test]
fn value_that_is_not_a_number_is_ignored() {
    let mut app = app();
    let entity = connect(&mut app);
    for (dial, key) in [
        (GamepadAxis::Other(4), GamepadButton::Other(3)),
        (GamepadAxis::LeftStickX, South),
    ] {
        let values = |value| [axis(entity, dial, value), button(entity, key, value)];
        frame(&mut app, values(f32::NAN));
        assert_eq!(events(&app), []);
        frame(&mut app, values(0.5));
        assert_eq!(events(&app).len(), 2);
        frame(&mut app, values(f32::NAN));
        assert_eq!(events(&app), []);
        let gamepad = app.world().get::<Gamepad>(entity).unwrap();
        assert_eq!(gamepad.get(dial), Some(0.5));
        assert_eq!(gamepad.get(key), Some(0.5));
    }
}

/// Between the thresholds for a release (0.65) and a press (0.75), a button keeps its state.
#[test]
fn button_keeps_its_state_between_the_thresholds() {
    let mut app = app();
    let gamepad = connect(&mut app);
    let mut changes = Vec::new();
    for value in [0.7, 0.8, 0.9, 0.7, 0.6] {
        frame(&mut app, [button(gamepad, South, value)]);
        let messages = app
            .world()
            .resource::<Messages<GamepadButtonStateChangedEvent>>();
        changes.push(
            messages
                .iter_current_update_messages()
                .map(|event| event.state)
                .next(),
        );
    }
    let pressed = Some(ButtonState::Pressed);
    let released = Some(ButtonState::Released);
    assert_eq!(changes, [None, pressed, None, None, released]);
    idle_frame(&mut app);
    assert_eq!(events(&app), []);
}

#[test]
fn rumble_drives_one_motor_or_both() {
    let intensity = |strong_motor, weak_motor| GamepadRumbleIntensity {
        strong_motor,
        weak_motor,
    };
    assert_eq!(
        GamepadRumbleIntensity::weak_motor(0.25),
        intensity(0.0, 0.25)
    );
    assert_eq!(
        GamepadRumbleIntensity::strong_motor(0.75),
        intensity(0.75, 0.0)
    );

    let gamepad = spawn(&mut app());
    let add = GamepadRumbleRequest::Add {
        duration: Duration::from_secs(1),
        intensity: GamepadRumbleIntensity::MAX,
        gamepad,
    };
    assert_eq!(add.gamepad(), gamepad);
    assert_eq!(GamepadRumbleRequest::Stop { gamepad }.gamepad(), gamepad);
}
