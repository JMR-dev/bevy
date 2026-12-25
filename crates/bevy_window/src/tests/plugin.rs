//! What the plugin sets up: the primary window, closing windows, and leaving the app.

use crate::{
    ClosingWindow, CursorGrabMode, CursorOptions, DisplayTarget, ExitCondition, PrimaryWindow,
    RawHandleWrapperHolder, Window, WindowCloseRequested, WindowClosed, WindowClosing,
    WindowPlugin,
};
use bevy_app::{App, AppExit};
use bevy_ecs::{
    entity::Entity,
    message::Messages,
    query::{QueryFilter, With},
};

fn app(plugin: WindowPlugin) -> App {
    let mut app = App::new();
    app.add_plugins(plugin);
    app
}

fn find<F: QueryFilter>(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world.query_filtered::<Entity, F>().single(world).ok()
}

/// Asks to close the window, as its close button does, and runs a frame.
fn request_close(app: &mut App, window: Entity) {
    app.world_mut()
        .write_message(WindowCloseRequested { window });
    app.update();
}

#[test]
fn primary_window_has_the_settings_of_the_plugin() {
    let target = DisplayTarget {
        hdr: true,
        ..Default::default()
    };
    let mut app = app(WindowPlugin {
        primary_window: Some(Window {
            title: "Settings".into(),
            ..Default::default()
        }),
        primary_cursor_options: Some(CursorOptions {
            grab_mode: CursorGrabMode::Locked,
            ..Default::default()
        }),
        primary_display_target: Some(target),
        ..Default::default()
    });
    let window = find::<With<PrimaryWindow>>(&mut app).unwrap();
    let window = app.world().entity(window);
    assert_eq!(window.get::<Window>().unwrap().title, "Settings");
    let cursor = window.get::<CursorOptions>().unwrap();
    assert_eq!(cursor.grab_mode, CursorGrabMode::Locked);
    assert_eq!(window.get::<DisplayTarget>(), Some(&target));
    let handles = window.get::<RawHandleWrapperHolder>().unwrap();
    assert!(handles.0.lock().unwrap().is_none());
}

#[test]
fn cursor_and_display_have_defaults_without_settings() {
    let mut app = app(WindowPlugin {
        primary_cursor_options: None,
        primary_display_target: None,
        ..Default::default()
    });
    let window = find::<With<PrimaryWindow>>(&mut app).unwrap();
    let window = app.world().entity(window);
    assert!(window.contains::<CursorOptions>());
    assert_eq!(
        window.get::<DisplayTarget>(),
        Some(&DisplayTarget::default())
    );
}

#[test]
fn app_without_windows_exits_by_default() {
    let mut app = app(WindowPlugin {
        primary_window: None,
        ..Default::default()
    });
    assert_eq!(find::<With<Window>>(&mut app), None);
    // Backends write these two themselves. The other messages are checked by the event tests.
    assert!(app.world().contains_resource::<Messages<WindowClosing>>());
    assert!(app.world().contains_resource::<Messages<WindowClosed>>());
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn window_closes_one_frame_after_the_request() {
    let mut app = app(WindowPlugin::default());
    let window = find::<With<PrimaryWindow>>(&mut app).unwrap();
    app.update();
    assert!(!app.world().entity(window).contains::<ClosingWindow>());

    request_close(&mut app, window);
    assert!(app.world().entity(window).contains::<ClosingWindow>());
    assert_eq!(app.should_exit(), None);

    // The app exits in the frame that closes its last window. Another click on the close button
    // in the same frame changes nothing.
    request_close(&mut app, window);
    assert!(app.world().get_entity(window).is_err());
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn request_is_ignored_if_the_app_closes_windows_itself() {
    let mut app = app(WindowPlugin {
        close_when_requested: false,
        ..Default::default()
    });
    let window = find::<With<PrimaryWindow>>(&mut app).unwrap();
    request_close(&mut app, window);
    app.update();
    let window = app.world().entity(window);
    assert!(window.contains::<Window>() && !window.contains::<ClosingWindow>());
}

/// Whether the app exits after its primary window is gone, and then after all windows are.
fn exits_without_primary_and_without_any(exit_condition: ExitCondition) -> [bool; 2] {
    let mut app = app(WindowPlugin {
        exit_condition,
        ..Default::default()
    });
    let primary = find::<With<PrimaryWindow>>(&mut app).unwrap();
    let other = app.world_mut().spawn(Window::default()).id();
    app.update();
    assert_eq!(app.should_exit(), None);
    [primary, other].map(|window| {
        app.world_mut().despawn(window);
        app.update();
        app.should_exit() == Some(AppExit::Success)
    })
}

#[test]
fn exit_condition_says_which_window_keeps_the_app_running() {
    let exits = exits_without_primary_and_without_any;
    assert_eq!(exits(ExitCondition::OnPrimaryClosed), [true, true]);
    assert_eq!(exits(ExitCondition::OnAllClosed), [false, true]);
    assert_eq!(exits(ExitCondition::DontExit), [false, false]);
}
