#![expect(
    unsafe_code,
    reason = "These tests exist to call the unsafe functions of the handle wrapper."
)]

use crate::{DisplayHandleResource, RawHandleWrapper, WindowWrapper};
use alloc::{format, sync::Arc};
use core::num::NonZeroU32;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WebDisplayHandle, WebWindowHandle, WindowHandle, XcbDisplayHandle,
    XcbWindowHandle,
};

/// A window as a backend for the web would have it: its handle is the number of a canvas, which
/// needs no window system. Without a number, the window doesn't exist at the moment.
struct Canvas {
    id: Option<u32>,
    alive: Arc<()>,
}

impl Canvas {
    fn new(id: Option<u32>) -> Self {
        Self {
            id,
            alive: Arc::new(()),
        }
    }
}

impl HasWindowHandle for Canvas {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let id = self.id.ok_or(HandleError::Unavailable)?;
        // SAFETY: A handle for the web is a number, and has no pointer that could dangle.
        Ok(unsafe { WindowHandle::borrow_raw(WebWindowHandle::new(id).into()) })
    }
}

impl HasDisplayHandle for Canvas {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::web())
    }
}

fn web_display() -> RawDisplayHandle {
    RawDisplayHandle::Web(WebDisplayHandle::new())
}

#[test]
fn wrapper_gives_access_to_the_window() {
    let window = WindowWrapper::new(Canvas::new(Some(7)));
    assert_eq!(window.id, Some(7));
}

#[test]
fn window_lives_as_long_as_its_handles() {
    let canvas = Canvas::new(Some(7));
    let alive = Arc::downgrade(&canvas.alive);
    let window = WindowWrapper::new(canvas);
    let handles = RawHandleWrapper::new(&window).unwrap();
    let copy = handles.clone();
    drop(window);
    drop(handles);
    assert!(alive.upgrade().is_some());
    drop(copy);
    assert!(alive.upgrade().is_none());
}

#[test]
fn handles_are_those_of_the_window() {
    let window = WindowWrapper::new(Canvas::new(Some(7)));
    let handles = RawHandleWrapper::new(&window).unwrap();
    let expected = RawWindowHandle::Web(WebWindowHandle::new(7));
    assert_eq!(handles.get_window_handle(), expected);
    assert_eq!(handles.get_display_handle(), web_display());

    // SAFETY: Handles for the web are valid on every thread.
    let locked = unsafe { handles.get_handle() };
    assert_eq!(locked.window_handle().unwrap().as_raw(), expected);
    assert_eq!(locked.display_handle().unwrap().as_raw(), web_display());
}

#[test]
fn handles_can_be_replaced() {
    let window = WindowWrapper::new(Canvas::new(Some(7)));
    let mut handles = RawHandleWrapper::new(&window).unwrap();
    let xcb_window = RawWindowHandle::Xcb(XcbWindowHandle::new(NonZeroU32::new(9).unwrap()));
    let xcb_display = RawDisplayHandle::Xcb(XcbDisplayHandle::new(None, 3));
    // SAFETY: Neither handle has a pointer, and nothing passes them to a window system.
    unsafe {
        handles
            .set_window_handle(xcb_window)
            .set_display_handle(xcb_display);
    }
    assert_eq!(handles.get_window_handle(), xcb_window);
    assert_eq!(handles.get_display_handle(), xcb_display);
}

#[test]
fn window_without_a_handle_is_an_error() {
    let window = WindowWrapper::new(Canvas::new(None));
    let error = RawHandleWrapper::new(&window).unwrap_err();
    assert!(matches!(error, HandleError::Unavailable), "{error}");
}

#[test]
fn display_resource_owns_the_display() {
    let canvas = Canvas::new(None);
    let alive = Arc::downgrade(&canvas.alive);
    let resource = DisplayHandleResource::new(canvas);
    assert_eq!(resource.display_handle().unwrap().as_raw(), web_display());
    assert_eq!(format!("{resource:?}"), "DisplayHandleResource { .. }");
    assert!(alive.upgrade().is_some());
    drop(resource);
    assert!(alive.upgrade().is_none());
}
