//! Reflection rebuilds each type from a dynamic value, and refuses values of other types.

use super::two_entities;
use crate::*;
use alloc::{boxed::Box, format, vec};
use bevy_ecs::{entity::Entity, prelude::ReflectMessage};
use bevy_math::{CompassOctant, DVec2, IVec2, UVec2, Vec2};
use bevy_reflect::{ApplyError, FromReflect, GetTypeRegistration, Reflect, ReflectKind};
use core::fmt::Debug;

/// The parts of `value` should differ from the defaults, or losing one goes unnoticed.
#[track_caller]
fn check<T: Reflect + FromReflect + Debug>(mut value: T) {
    let expected = format!("{value:?}");
    let dynamic = value.to_dynamic().unwrap();
    let rebuilt = T::from_reflect(&*dynamic).unwrap();
    assert_eq!(format!("{rebuilt:?}"), expected);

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
    assert_eq!(format!("{value:?}"), expected);
}

/// Checks a message, which reflection must also be able to send.
#[track_caller]
fn check_message<T: Reflect + FromReflect + GetTypeRegistration + Debug>(value: T) {
    check(value);
    assert!(T::get_type_registration().contains::<ReflectMessage>());
}

fn window() -> Entity {
    two_entities()[1]
}

#[test]
fn messages_about_a_window() {
    let window = window();
    check_message(WindowCreated { window });
    check_message(WindowCloseRequested { window });
    check(WindowClosed { window });
    check(WindowClosing { window });
    check_message(WindowDestroyed { window });
    check_message(CursorEntered { window });
    check_message(CursorLeft { window });
    check_message(RequestRedraw);
    check_message(AppLifecycle::Suspended);
    check_message(WindowResized {
        window,
        width: 1.0,
        height: 2.0,
    });
    check_message(WindowFocused {
        window,
        focused: true,
    });
    check_message(WindowOccluded {
        window,
        occluded: true,
    });
    check_message(WindowScaleFactorChanged {
        window,
        scale_factor: 1.5,
    });
    check_message(WindowBackendScaleFactorChanged {
        window,
        scale_factor: 1.5,
    });
    check_message(WindowMoved {
        window,
        position: IVec2::new(1, 2),
    });
    check_message(WindowThemeChanged {
        window,
        theme: WindowTheme::Dark,
    });
}

#[test]
fn messages_from_the_user() {
    let window = window();
    check_message(CursorMoved {
        window,
        position: Vec2::new(1.0, 2.0),
        delta: Some(Vec2::new(3.0, 4.0)),
    });
    let cursor = RawCursorMoved {
        window,
        physical_position: DVec2::new(1.0, 2.0),
    };
    check(cursor.clone());
    check_message(WindowEvent::from(cursor));
    check_message(FileDragAndDrop::DroppedFile {
        window,
        path_buf: "folder/file.txt".into(),
    });
    check_message(Ime::Preedit {
        window,
        value: "é".into(),
        cursor: Some((1, 2)),
    });
}

#[test]
fn window_and_its_state() {
    let mut window = Window {
        title: "Reflected".into(),
        name: Some("name".into()),
        resolution: WindowResolution::new(640, 480).with_scale_factor_override(1.5),
        ime_position: Vec2::new(1.0, 2.0),
        recognize_pan_gesture: Some((2, 3)),
        ..Default::default()
    };
    window.set_maximized(true);
    window.set_minimized(false);
    window.start_drag_move();
    window.start_drag_resize(CompassOctant::NorthEast);
    window.set_physical_cursor_position(Some(DVec2::new(3.0, 4.0)));
    check(window.internal);
    check(window.resolution.clone());
    check(window);
    check(PrimaryWindow);
    let reference = WindowRef::Entity(self::window());
    check(reference);
    check(reference.normalize(None).unwrap());
}

#[test]
fn settings_of_a_window() {
    check(WindowResizeConstraints {
        min_width: 1.0,
        min_height: 2.0,
        max_width: 3.0,
        max_height: 4.0,
    });
    check(CursorOptions {
        visible: false,
        grab_mode: CursorGrabMode::Confined,
        hit_test: false,
    });
    check(EnabledButtons {
        minimize: false,
        maximize: true,
        close: false,
    });
    check(WindowPosition::At(IVec2::new(1, 2)));
    check(CursorGrabMode::Locked);
    check(MonitorSelection::Index(3));
    check(PresentMode::Mailbox);
    check(CompositeAlphaMode::Inherit);
    check(WindowMode::BorderlessFullscreen(MonitorSelection::Current));
    check(WindowLevel::AlwaysOnTop);
    check(WindowTheme::Dark);
    check(ScreenEdge::Left);
    check(SystemCursorIcon::ZoomIn);
    check(CursorIcon::from(SystemCursorIcon::ZoomIn));
    check(CursorSystems::Update);
}

#[test]
fn monitor_and_its_modes() {
    let mode = VideoMode {
        physical_size: UVec2::new(1920, 1080),
        bit_depth: 24,
        refresh_rate_millihertz: 60_000,
    };
    check(mode);
    check(VideoModeSelection::Specific(mode));
    check(PrimaryMonitor);
    check(Monitor {
        name: Some("left".into()),
        physical_height: 1080,
        physical_width: 1920,
        physical_position: IVec2::new(1, 2),
        refresh_rate_millihertz: Some(50_000),
        scale_factor: 1.5,
        video_modes: vec![mode],
    });
}

#[test]
fn colors_of_the_display() {
    let target = DisplayTarget {
        hdr: true,
        color_space_override: Some(SurfaceColorSpace::Pq),
        paper_white_nits: Some(1.0),
        peak_luminance_nits: Some(2.0),
        min_luminance_nits: Some(0.5),
    };
    check(target);
    check(target.resolve(SurfaceColorSpace::Pq));
    check(SurfaceColorSpace::Pq);
    check(TransferFunction::Linear);
    let supported = SurfaceColorSpaces::EMPTY.with(SurfaceColorSpace::Pq);
    check(supported);
    check(WindowSurfaceColorSpaces {
        resolved: SurfaceColorSpace::Pq,
        supported,
    });
}

#[cfg(feature = "custom_cursor")]
#[test]
fn custom_cursors() {
    let url = CustomCursorUrl {
        url: "https://example.com/cursor.png".into(),
        hotspot: (1, 2),
    };
    check(url.clone());
    check(CustomCursor::Url(url));
    check(CustomCursorImage {
        flip_y: true,
        hotspot: (3, 4),
        ..Default::default()
    });
}
