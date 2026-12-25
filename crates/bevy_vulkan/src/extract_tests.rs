use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::AssetPlugin;
use bevy_ecs::prelude::*;
use bevy_window::{RawHandleWrapper, Window, WindowWrapper};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WebDisplayHandle, WebWindowHandle, WindowHandle,
};

use crate::window::{ExtractedVulkanWindow, VulkanWindowFailed};
use crate::{VulkanApp, VulkanPlugin};

/// A window with a number for a handle. The tests have no display, so nothing
/// opens it.
struct NumberedWindow(u32);

impl NumberedWindow {
    fn raw(&self) -> RawWindowHandle {
        RawWindowHandle::Web(WebWindowHandle::new(self.0))
    }

    fn wrapper(self) -> RawHandleWrapper {
        RawHandleWrapper::new(&WindowWrapper::new(self)).unwrap()
    }
}

impl HasWindowHandle for NumberedWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the handle is a number, which stays valid.
        Ok(unsafe { WindowHandle::borrow_raw(self.raw()) })
    }
}

impl HasDisplayHandle for NumberedWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: the handle has no data.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Web(WebDisplayHandle::new())) })
    }
}

/// An app with one window, after the first frame.
fn app_with_window(window: NumberedWindow) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin::default(),
        VulkanPlugin::default(),
    ));
    app.finish();
    let entity = app
        .world_mut()
        .spawn((Window::default(), window.wrapper()))
        .id();
    app.update();
    (app, entity)
}

/// The handles in the sub-app.
fn extracted_handles(app: &mut App) -> Vec<RawWindowHandle> {
    let world = app.sub_app_mut(VulkanApp).world_mut();
    let mut windows = world.query::<&ExtractedVulkanWindow>();
    windows
        .iter(world)
        .map(|window| window.handle.get_window_handle())
        .collect()
}

/// Android destroys the native window when it suspends the app.
#[test]
fn a_window_without_a_handle_leaves_the_sub_app() {
    let (mut app, window) = app_with_window(NumberedWindow(1));
    assert_eq!(extracted_handles(&mut app), [NumberedWindow(1).raw()]);

    app.world_mut()
        .entity_mut(window)
        .remove::<RawHandleWrapper>();
    app.update();
    assert!(extracted_handles(&mut app).is_empty());

    app.world_mut()
        .entity_mut(window)
        .insert(NumberedWindow(2).wrapper());
    app.update();
    assert_eq!(extracted_handles(&mut app), [NumberedWindow(2).raw()]);
}

#[test]
fn a_replaced_handle_replaces_the_window_in_the_sub_app() {
    let (mut app, window) = app_with_window(NumberedWindow(1));
    let world = app.sub_app_mut(VulkanApp).world_mut();
    let mut windows = world.query_filtered::<Entity, With<ExtractedVulkanWindow>>();
    let extracted = windows.single(world).unwrap();
    world.entity_mut(extracted).insert(VulkanWindowFailed);

    app.world_mut()
        .entity_mut(window)
        .insert(NumberedWindow(2).wrapper());
    // The old window goes in one frame, and the new one comes in the next.
    app.update();
    app.update();
    assert_eq!(extracted_handles(&mut app), [NumberedWindow(2).raw()]);
    let world = app.sub_app(VulkanApp).world();
    assert!(!world.entity(extracted).contains::<VulkanWindowFailed>());
}

#[test]
fn a_resized_window_keeps_its_state() {
    let (mut app, window) = app_with_window(NumberedWindow(1));
    let world = app.sub_app_mut(VulkanApp).world_mut();
    let mut windows = world.query_filtered::<Entity, With<ExtractedVulkanWindow>>();
    let extracted = windows.single(world).unwrap();
    world.entity_mut(extracted).insert(VulkanWindowFailed);

    let mut resized = app.world_mut().get_mut::<Window>(window).unwrap();
    resized.resolution.set_physical_resolution(321, 123);
    app.update();
    let world = app.sub_app(VulkanApp).world();
    let window = world.get::<ExtractedVulkanWindow>(extracted).unwrap();
    assert_eq!(window.physical_size, (321, 123));
    assert!(world.entity(extracted).contains::<VulkanWindowFailed>());
}
