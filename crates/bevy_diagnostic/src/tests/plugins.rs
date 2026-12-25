use super::value;
use crate::{
    DiagnosticsPlugin, DiagnosticsStore, EntityCountDiagnosticsPlugin, FrameCount,
    FrameCountPlugin, FrameTimeDiagnosticsPlugin,
};
use bevy_app::App;
use bevy_time::{Real, Time};
use core::time::Duration;

#[test]
fn plugin_brings_an_empty_store() {
    let mut app = App::new();
    app.add_plugins(DiagnosticsPlugin);
    let store = app.world().resource::<DiagnosticsStore>();
    assert_eq!(store.iter().count(), 0);
}

/// A frame of 20 ms makes 50 frames per second.
#[test]
fn frame_time_is_measured_in_milliseconds() {
    use FrameTimeDiagnosticsPlugin as Plugin;

    let mut app = App::new();
    app.init_resource::<Time<Real>>()
        .add_plugins((FrameCountPlugin, Plugin::new(9)));
    app.update();
    // No time has passed yet, and 1 / 0 would be infinite.
    assert_eq!(value(&app, &Plugin::FRAME_COUNT), Some(0.0));
    assert_eq!(value(&app, &Plugin::FRAME_TIME), None);
    assert_eq!(value(&app, &Plugin::FPS), None);

    let mut time = app.world_mut().resource_mut::<Time<Real>>();
    // The clock starts with its first update.
    time.update_with_duration(Duration::ZERO);
    time.update_with_duration(Duration::from_millis(20));
    app.update();
    assert_eq!(value(&app, &Plugin::FRAME_COUNT), Some(1.0));
    let milliseconds = value(&app, &Plugin::FRAME_TIME).unwrap();
    assert!((milliseconds - 20.0).abs() < 1e-9, "{milliseconds}");
    let fps = value(&app, &Plugin::FPS).unwrap();
    assert!((fps - 50.0).abs() < 1e-9, "{fps}");

    let store = app.world().resource::<DiagnosticsStore>();
    for (path, suffix) in [(Plugin::FRAME_TIME, "ms"), (Plugin::FPS, "")] {
        let diagnostic = store.get(&path).unwrap();
        assert_eq!(diagnostic.get_max_history_length(), 9);
        assert_eq!(diagnostic.suffix, suffix);
    }
}

/// Both values are documented: 120 for each new diagnostic, and `2 / (history_length + 1)`.
#[test]
fn frame_time_has_the_documented_defaults() {
    let plugin = FrameTimeDiagnosticsPlugin::default();
    assert_eq!(plugin.max_history_length, 120);
    assert_eq!(plugin.smoothing_factor, 2.0 / 121.0);
    assert_eq!(
        EntityCountDiagnosticsPlugin::default().max_history_length,
        120
    );
}

#[test]
fn entities_are_counted_in_each_frame() {
    let count = |app: &App| value(app, &EntityCountDiagnosticsPlugin::ENTITY_COUNT).unwrap();
    let mut app = App::new();
    app.add_plugins(EntityCountDiagnosticsPlugin::new(5));
    app.update();
    let before = count(&app);
    let entities = [(); 3].map(|()| app.world_mut().spawn_empty().id());
    app.update();
    assert_eq!(count(&app), before + 3.0);
    app.world_mut().despawn(entities[1]);
    app.update();
    assert_eq!(count(&app), before + 2.0);
}

#[test]
fn frame_count_wraps() {
    let mut app = App::new();
    app.add_plugins(FrameCountPlugin)
        .insert_resource(FrameCount(u32::MAX));
    app.update();
    assert_eq!(*app.world().resource::<FrameCount>(), FrameCount(0));
}

#[cfg(feature = "serialize")]
#[test]
fn frame_count_is_only_read_from_a_number() {
    use serde_test::{assert_de_tokens_error, Token};

    assert_de_tokens_error::<FrameCount>(
        &[Token::Str("7")],
        "invalid type: string \"7\", expected bevy_diagnostic::frame_count::FrameCount",
    );
}
