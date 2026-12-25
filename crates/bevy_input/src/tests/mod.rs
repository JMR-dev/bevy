//! Tests that send the plugin what a backend would, and look at the state that systems read.

mod conditions;
mod devices;
mod gamepad;
mod gamepad_settings;
#[cfg(feature = "bevy_reflect")]
mod reflection;

use crate::{
    gamepad::GamepadRumbleRequest,
    gestures::{DoubleTapGesture, PanGesture, PinchGesture, RotationGesture},
    InputPlugin,
};
use bevy_app::App;
use bevy_ecs::{
    entity::Entity,
    message::{Message, Messages},
};

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(InputPlugin);
    app
}

/// Runs a frame in which the messages arrive.
fn frame<M: Message>(app: &mut App, messages: impl IntoIterator<Item = M>) {
    let mut received = app.world_mut().resource_mut::<Messages<M>>();
    received.write_batch(messages);
    app.update();
}

/// Runs a frame in which nothing happens.
fn idle_frame(app: &mut App) {
    app.update();
}

fn spawn(app: &mut App) -> Entity {
    app.world_mut().spawn_empty().id()
}

/// Other crates write these, and none of this crate's systems reads them.
#[test]
fn plugin_registers_messages_that_it_does_not_read() {
    let app = app();
    let world = app.world();
    assert!(world.contains_resource::<Messages<PinchGesture>>());
    assert!(world.contains_resource::<Messages<RotationGesture>>());
    assert!(world.contains_resource::<Messages<DoubleTapGesture>>());
    assert!(world.contains_resource::<Messages<PanGesture>>());
    assert!(world.contains_resource::<Messages<GamepadRumbleRequest>>());
    #[cfg(feature = "unified")]
    assert!(world.contains_resource::<Messages<crate::unified::InputMessage>>());
}
