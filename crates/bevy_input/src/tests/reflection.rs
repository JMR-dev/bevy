//! Reflection rebuilds each type from a dynamic value, and refuses values of other types.

use super::devices::french_a;
use crate::{gamepad::*, gestures::*, keyboard::*, mouse::*, prelude::*, touch::*, ButtonState};
use alloc::{boxed::Box, format};
use bevy_ecs::{entity::Entity, prelude::ReflectMessage, world::World};
use bevy_math::Vec2;
use bevy_reflect::{
    ApplyError, FromReflect, GetTypeRegistration, PartialReflect, Reflect, ReflectKind,
};
use core::{fmt::Debug, time::Duration};

/// The parts of `value` should differ from the defaults, or losing one goes unnoticed.
#[track_caller]
fn check<T: Reflect + FromReflect + Debug>(mut value: T) {
    let expected = format!("{value:?}");
    let dynamic = value.to_dynamic().unwrap();
    let rebuilt = T::from_reflect(&*dynamic).unwrap();
    assert_eq!(format!("{rebuilt:?}"), expected);
    check_refusal(&mut value);
    assert_eq!(format!("{value:?}"), expected);
}

#[track_caller]
fn check_refusal(value: &mut dyn Reflect) {
    let refused = value.set(Box::new(5_u32)).unwrap_err();
    assert_eq!(refused.downcast_ref::<u32>(), Some(&5));
    let error = value.try_apply(&5_u32).unwrap_err();
    let from_opaque = matches!(
        error,
        ApplyError::MismatchedKinds {
            from_kind: ReflectKind::Opaque,
            ..
        }
    );
    assert!(from_opaque, "{error}");
}

/// Checks a message, which reflection must also be able to send.
#[track_caller]
fn check_message<T: Reflect + FromReflect + GetTypeRegistration + Debug>(value: T) {
    check(value);
    assert!(T::get_type_registration().contains::<ReflectMessage>());
}

fn entity() -> Entity {
    let mut world = World::new();
    world.spawn_empty();
    world.spawn_empty().id()
}

#[test]
fn keyboard() {
    let input = french_a(ButtonState::Pressed, entity());
    check(input.key_code);
    check(input.logical_key.clone());
    check(input.state);
    check_message(input);
    check_message(KeyboardFocusLost);
    check(NativeKeyCode::Xkb(38));
    check(NativeKey::Web("AltGraph".into()));
}

#[test]
fn mouse_and_gestures() {
    let window = entity();
    let delta = Vec2::new(1.0, 2.0);
    check(MouseButton::Other(7));
    check_message(MouseButtonInput {
        button: MouseButton::Other(7),
        state: ButtonState::Released,
        window,
    });
    check_message(MouseMotion { delta });
    check_message(MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 1.0,
        y: 2.0,
        window,
        phase: TouchPhase::Ended,
    });
    check(MouseScrollUnit::Pixel);
    check(MouseScrollPixelsPerLine::default());
    check(AccumulatedMouseMotion { delta });
    check(AccumulatedMouseScroll {
        unit: MouseScrollUnit::Pixel,
        delta,
    });
    check_message(PinchGesture(0.5));
    check_message(RotationGesture(-0.5));
    check_message(DoubleTapGesture);
    check_message(PanGesture(delta));
}

#[test]
fn touchscreen() {
    let force = ForceTouch::Calibrated {
        force: 1.0,
        max_possible_force: 2.0,
        altitude_angle: Some(0.5),
    };
    check(force);
    check(TouchPhase::Canceled);
    check_message(TouchInput {
        phase: TouchPhase::Moved,
        position: Vec2::new(1.0, 2.0),
        window: entity(),
        force: Some(force),
        id: 3,
    });
}

#[test]
fn gamepads() {
    let entity = entity();
    let button = GamepadButton::Other(3);
    let axis = GamepadAxis::Other(4);
    let connection = GamepadConnection::Connected {
        name: "name".into(),
        vendor_id: Some(1),
        product_id: Some(2),
    };
    check(button);
    check(axis);
    check(GamepadInput::from(axis));
    check(connection.clone());
    let connected = GamepadConnectionEvent::new(entity, connection);
    check_message(GamepadEvent::from(connected.clone()));
    check_message(RawGamepadEvent::from(connected.clone()));
    check_message(connected);
    check_message(RawGamepadButtonChangedEvent::new(entity, button, 0.5));
    check_message(RawGamepadAxisChangedEvent::new(entity, axis, 0.5));
    let state = ButtonState::Pressed;
    check_message(GamepadButtonStateChangedEvent::new(entity, button, state));
    check_message(GamepadButtonChangedEvent::new(entity, button, state, 0.5));
    check_message(GamepadAxisChangedEvent::new(entity, axis, 0.5));

    // A gamepad and its settings hold maps, whose order can change.
    check_refusal(&mut Gamepad::default());
    let mut settings = GamepadSettings::default();
    check_refusal(&mut settings);
    settings.default_axis_settings.set_threshold(0.5);
    settings.default_button_settings.set_press_threshold(0.9);
    check(settings.default_axis_settings);
    check(settings.default_button_settings);
    check(ButtonAxisSettings {
        high: 0.9,
        low: 0.1,
        threshold: 0.2,
    });
}

#[test]
fn rumble() {
    let intensity = GamepadRumbleIntensity {
        strong_motor: 0.25,
        weak_motor: 0.75,
    };
    check(intensity);
    let gamepad = entity();
    let mut request = GamepadRumbleRequest::Add {
        duration: Duration::from_secs(2),
        intensity,
        gamepad,
    };
    check_refusal(&mut request);
    let dynamic = request.to_dynamic().unwrap();
    let rebuilt = GamepadRumbleRequest::from_reflect(&*dynamic).unwrap();
    assert_eq!(rebuilt.gamepad(), gamepad);
}

fn timestamp() -> InputTimestamp {
    InputTimestamp {
        time_since_startup: Duration::from_millis(1500),
        source: TimestampSource::Synthetic,
    }
}

#[test]
fn timestamps() {
    check(TimestampSource::Synthetic);
    check(timestamp());
}

#[cfg(feature = "unified")]
#[test]
fn unified_input() {
    use crate::unified::*;

    let button = ButtonControl::Gamepad(GamepadButton::East);
    let throttle = ThrottleControl::Gamepad(GamepadButton::LeftTrigger2);
    let axis = AxisControl::Gamepad(GamepadAxis::LeftZ);
    let stick = DualAxisControl::Joystick(GamepadStick::Right);
    check(button.clone());
    check(throttle);
    check(axis);
    check(GamepadStick::Right);
    check(stick);
    check(DeltaControl::Touchpad(5));
    check(Control::Button(button.clone()));
    check(InputValue::Throttle(0.5));
    check_message(InputMessage {
        control: Control::Button(button),
        value: InputValue::Button(true),
        repeated: true,
        device: entity(),
        window: Some(entity()),
        timestamp: timestamp(),
    });
}

#[test]
fn states_refuse_other_types() {
    check_refusal(&mut Axis::<GamepadInput>::default());
    check_refusal(&mut ButtonInput::<KeyCode>::default());
}
