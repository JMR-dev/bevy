use super::{logged, two_entities};
use crate::{
    CursorGrabMode, CursorOptions, DisplayTarget, HasWindows, Monitor, MonitorSelection, OnMonitor,
    PresentMode, Window, WindowPosition, WindowRef, WindowResizeConstraints, WindowResolution,
};
use bevy_ecs::{entity::ContainsEntity, world::World};
use bevy_math::{CompassOctant, DVec2, IVec2, UVec2, Vec2};

#[track_caller]
fn check_sizes(resolution: WindowResolution, physical: UVec2, logical: Vec2, scale_factor: f32) {
    let window = Window {
        resolution,
        ..Default::default()
    };
    assert_eq!(window.physical_size(), physical);
    assert_eq!(window.physical_width(), physical.x);
    assert_eq!(window.physical_height(), physical.y);
    assert_eq!(window.size(), logical);
    assert_eq!(window.width(), logical.x);
    assert_eq!(window.height(), logical.y);
    assert_eq!(window.scale_factor(), scale_factor);
}

/// Documented as `physical_pixels = logical_pixels * scale_factor`, with the override in place of
/// the scale factor that the backend reports.
#[test]
fn logical_size_is_the_physical_one_without_the_scale() {
    let physical = UVec2::new(1000, 600);
    let mut resolution = WindowResolution::new(1000, 600);
    check_sizes(resolution.clone(), physical, Vec2::new(1000.0, 600.0), 1.0);

    resolution.set_scale_factor(2.0);
    check_sizes(resolution.clone(), physical, Vec2::new(500.0, 300.0), 2.0);
    assert_eq!(resolution.scale_factor_override(), None);

    let mut resolution = resolution.with_scale_factor_override(1.25);
    check_sizes(resolution.clone(), physical, Vec2::new(800.0, 480.0), 1.25);
    assert_eq!(resolution.scale_factor_override(), Some(1.25));
    assert_eq!(resolution.base_scale_factor(), 2.0);

    resolution.set_scale_factor_override(None);
    check_sizes(resolution, physical, Vec2::new(500.0, 300.0), 2.0);
}

#[test]
fn resolution_can_be_set_in_both_units() {
    let mut resolution = WindowResolution::default().with_scale_factor_override(1.25);
    resolution.set(400.0, 240.0);
    assert_eq!(resolution.physical_size(), UVec2::new(500, 300));
    resolution.set_physical_resolution(400, 240);
    assert_eq!(resolution.size(), Vec2::new(320.0, 192.0));
}

#[test]
fn new_window_keeps_its_logical_size_when_the_scale_is_known() {
    let mut resolution = WindowResolution::new(1000, 600);
    resolution.set_scale_factor_and_apply_to_physical_size(1.5);
    check_sizes(
        resolution,
        UVec2::new(1500, 900),
        Vec2::new(1000.0, 600.0),
        1.5,
    );
}

#[test]
fn resolution_comes_from_a_physical_size() {
    let expected = WindowResolution::new(640, 480);
    assert_eq!(WindowResolution::from((640, 480)), expected);
    assert_eq!(WindowResolution::from([640, 480]), expected);
    assert_eq!(WindowResolution::from(UVec2::new(640, 480)), expected);
}

#[test]
fn cursor_position_is_converted_between_the_units() {
    let mut window = Window::default();
    window.resolution.set_physical_resolution(1000, 600);
    window.resolution.set_scale_factor(2.0);
    assert_eq!(window.cursor_position(), None);

    window.set_cursor_position(Some(Vec2::new(30.0, 50.0)));
    assert_eq!(window.cursor_position(), Some(Vec2::new(30.0, 50.0)));
    let physical = Vec2::new(60.0, 100.0);
    assert_eq!(window.physical_cursor_position(), Some(physical));
    let request = window.internal.take_cursor_position_request();
    assert_eq!(request, Some(physical.as_dvec2()));

    // The window is 500 logical pixels wide, so the last column is 499.
    window.set_cursor_position(Some(Vec2::new(500.0, 50.0)));
    assert_eq!(window.cursor_position(), None);
    let request = window.internal.take_cursor_position_request();
    assert_eq!(request, Some(DVec2::new(1000.0, 100.0)));
}

#[test]
fn backend_takes_each_request_once() {
    let mut window = Window::default();
    let internal = &mut window.internal;
    assert_eq!(internal.take_maximize_request(), None);
    assert_eq!(internal.take_minimize_request(), None);
    assert_eq!(internal.take_resize_request(), None);
    assert!(!internal.take_move_request());

    window.set_maximized(true);
    window.set_minimized(false);
    window.start_drag_move();
    window.start_drag_resize(CompassOctant::SouthWest);
    window.set_physical_cursor_position(Some(DVec2::new(3.0, 4.0)));
    let internal = &mut window.internal;
    assert_eq!(internal.take_maximize_request(), Some(true));
    assert_eq!(internal.take_minimize_request(), Some(false));
    assert!(internal.take_move_request());
    let direction = internal.take_resize_request();
    assert_eq!(direction, Some(CompassOctant::SouthWest));
    let position = internal.take_cursor_position_request();
    assert_eq!(position, Some(DVec2::new(3.0, 4.0)));

    assert_eq!(internal.take_maximize_request(), None);
    assert_eq!(internal.take_minimize_request(), None);
    assert!(!internal.take_move_request());
    assert_eq!(internal.take_resize_request(), None);
    assert_eq!(internal.take_cursor_position_request(), None);
}

fn constraints(min: Vec2, max: Vec2) -> WindowResizeConstraints {
    WindowResizeConstraints {
        min_width: min.x,
        min_height: min.y,
        max_width: max.x,
        max_height: max.y,
    }
}

#[test]
fn valid_constraints_stay_as_they_are() {
    let valid = constraints(Vec2::new(200.0, 100.0), Vec2::new(200.0, 700.0));
    let messages = logged(|| {
        assert_eq!(valid.check_constraints(), valid);
        let default = WindowResizeConstraints::default();
        assert_eq!(default.check_constraints(), default);
    });
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn maximum_below_the_minimum_is_raised_with_a_warning() {
    let wide = constraints(Vec2::new(200.0, 100.0), Vec2::new(150.0, 700.0));
    let messages = logged(|| {
        let expected = constraints(Vec2::new(200.0, 100.0), Vec2::new(200.0, 700.0));
        assert_eq!(wide.check_constraints(), expected);
    });
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].starts_with("WARN"), "{messages:?}");
    assert!(messages[0].contains("width 150") && messages[0].contains("width 200"));

    let high = constraints(Vec2::new(200.0, 100.0), Vec2::new(300.0, 50.0));
    let messages = logged(|| {
        let expected = constraints(Vec2::new(200.0, 100.0), Vec2::new(300.0, 100.0));
        assert_eq!(high.check_constraints(), expected);
    });
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("height 50") && messages[0].contains("height 100"));
}

#[test]
fn window_has_at_least_one_pixel() {
    let empty = constraints(Vec2::new(0.0, -5.0), Vec2::new(300.0, 0.5));
    let expected = constraints(Vec2::ONE, Vec2::new(300.0, 1.0));
    assert_eq!(empty.check_constraints(), expected);
}

#[test]
fn window_reference_needs_a_primary_window_only_for_the_primary_one() {
    let [primary, other] = two_entities();
    let normalized =
        |reference: WindowRef, primary| reference.normalize(primary).map(|window| window.entity());
    assert_eq!(normalized(WindowRef::Primary, Some(primary)), Some(primary));
    assert_eq!(normalized(WindowRef::Primary, None), None);
    let reference = WindowRef::Entity(other);
    assert_eq!(normalized(reference, Some(primary)), Some(other));
    assert_eq!(normalized(reference, None), Some(other));
}

#[test]
fn position_changes_to_a_point_or_a_monitor() {
    let mut position = WindowPosition::new(IVec2::new(-20, 30));
    assert_eq!(position, WindowPosition::At(IVec2::new(-20, 30)));
    position.center(MonitorSelection::Index(1));
    let centered = WindowPosition::Centered(MonitorSelection::Index(1));
    assert_eq!(position, centered);
    position.set(IVec2::new(40, -50));
    assert_eq!(position, WindowPosition::At(IVec2::new(40, -50)));
}

/// The defaults that the documentation of the fields promises.
#[test]
fn window_has_the_documented_defaults() {
    let window = Window::default();
    assert!(window.fit_canvas_to_parent);
    assert!(window.borderless_game);
    assert_eq!(window.window_theme, None);
    assert_eq!(window.present_mode, PresentMode::Fifo);
    assert_eq!(window.position, WindowPosition::Automatic);

    let cursor = CursorOptions::default();
    assert!(cursor.visible && cursor.hit_test);
    assert_eq!(cursor.grab_mode, CursorGrabMode::None);
}

#[cfg(feature = "std")]
#[test]
fn title_is_the_name_of_the_executable() {
    let title = Window::default().title;
    // Cargo names a test's executable after the crate and a hash.
    assert!(title.starts_with("bevy_window-"), "{title}");
    assert!(!title.contains(['.', '/', '\\']), "{title}");
}

#[cfg(not(feature = "std"))]
#[test]
fn title_without_std_is_app() {
    assert_eq!(Window::default().title, "App");
}

#[test]
fn window_component_brings_its_options_along() {
    let mut world = World::new();
    let window = world.spawn(Window::default()).id();
    assert!(world.entity(window).contains::<CursorOptions>());
    let target = world.get::<DisplayTarget>(window);
    assert_eq!(target, Some(&DisplayTarget::default()));
}

#[test]
fn monitor_knows_its_size_and_windows() {
    let monitor = Monitor {
        name: None,
        physical_height: 1080,
        physical_width: 1920,
        physical_position: IVec2::ZERO,
        refresh_rate_millihertz: None,
        scale_factor: 1.0,
        video_modes: Default::default(),
    };
    assert_eq!(monitor.physical_size(), UVec2::new(1920, 1080));

    let mut world = World::new();
    let monitor = world.spawn(monitor).id();
    let window = world.spawn((Window::default(), OnMonitor(monitor))).id();
    let windows = world.get::<HasWindows>(monitor).unwrap();
    assert!(bevy_ecs::relationship::RelationshipTarget::iter(windows).eq([window]));
}
