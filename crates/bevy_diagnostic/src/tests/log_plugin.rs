use super::{logged, measure};
use crate::{
    Diagnostic, DiagnosticPath, LogDiagnosticsPlugin, LogDiagnosticsState, RegisterDiagnostic,
};
use alloc::{string::String, vec::Vec};
use bevy_app::{App, PostUpdate};
use bevy_ecs::schedule::SingleThreadedExecutor;
use bevy_platform::collections::HashSet;
use bevy_time::{Real, Time};
use core::time::Duration;

const SPEED: DiagnosticPath = DiagnosticPath::const_new("speed");
const COUNT: DiagnosticPath = DiagnosticPath::const_new("test/count");
const EMPTY: DiagnosticPath = DiagnosticPath::const_new("empty");
const DISABLED: DiagnosticPath = DiagnosticPath::const_new("disabled");
const NOT_FINITE: DiagnosticPath = DiagnosticPath::const_new("finite");

/// Written by hand from the comments in the plugin: paths as wide as the longest, numbers with
/// six digits, and an average only if there is a history.
const SPEED_LINE: &str = "INFO bevy_diagnostic: speed     :    4.000000ms (avg 3.000000ms)";
const COUNT_LINE: &str = "INFO bevy_diagnostic: test/count: 7.000000";

fn app(plugin: LogDiagnosticsPlugin) -> App {
    let mut speed = Diagnostic::new(SPEED).with_suffix("ms");
    measure(&mut speed, 1.0, &[2.0, 4.0]);
    let mut count = Diagnostic::new(COUNT).with_max_history_length(1);
    measure(&mut count, 1.0, &[6.0, 7.0]);
    let mut disabled = Diagnostic::new(DISABLED);
    measure(&mut disabled, 1.0, &[8.0]);
    disabled.is_enabled = false;
    // It has a smoothed value from before, and no average.
    let mut not_finite = Diagnostic::new(NOT_FINITE).with_max_history_length(2);
    measure(&mut not_finite, 1.0, &[9.0, f64::NAN, f64::INFINITY]);

    let mut app = App::new();
    let mut time = Time::<Real>::default();
    // The clock starts with its first update.
    time.update_with_duration(Duration::ZERO);
    app.insert_resource(time)
        .register_diagnostic(speed)
        .register_diagnostic(count)
        .register_diagnostic(disabled)
        .register_diagnostic(not_finite)
        .register_diagnostic(Diagnostic::new(EMPTY))
        .add_plugins(plugin)
        .edit_schedule(PostUpdate, |schedule| {
            // The logger only sees messages of the thread that runs the test.
            schedule.set_executor(SingleThreadedExecutor::new());
        });
    app
}

/// What a frame logs that is this long, in alphabetical order.
fn log_after(app: &mut App, milliseconds: u64) -> Vec<String> {
    let mut time = app.world_mut().resource_mut::<Time<Real>>();
    time.update_with_duration(Duration::from_millis(milliseconds));
    let mut messages = logged(|| app.update());
    messages.sort();
    messages
}

#[test]
fn values_are_logged_once_per_second() {
    let mut app = app(LogDiagnosticsPlugin::default());
    assert!(log_after(&mut app, 900).is_empty());
    assert_eq!(log_after(&mut app, 200), [SPEED_LINE, COUNT_LINE]);
    assert!(log_after(&mut app, 800).is_empty());
    assert_eq!(log_after(&mut app, 200), [SPEED_LINE, COUNT_LINE]);
}

fn change_state<R>(app: &mut App, change: impl FnOnce(&mut LogDiagnosticsState) -> R) -> R {
    change(&mut app.world_mut().resource_mut::<LogDiagnosticsState>())
}

#[test]
fn new_duration_starts_over() {
    let mut app = app(LogDiagnosticsPlugin::default());
    log_after(&mut app, 900);
    change_state(&mut app, |state| {
        state.set_timer_duration(Duration::from_millis(500));
    });
    assert!(log_after(&mut app, 400).is_empty());
    assert_eq!(log_after(&mut app, 200).len(), 2);
}

#[test]
fn filter_says_what_is_logged() {
    let filter = HashSet::from([COUNT, DISABLED, DiagnosticPath::new("unknown")]);
    let mut app = app(LogDiagnosticsPlugin::filtered(filter));
    assert_eq!(log_after(&mut app, 1000), [COUNT_LINE]);

    assert!(change_state(&mut app, |state| state.add_filter(SPEED)));
    assert!(!change_state(&mut app, |state| state.add_filter(SPEED)));
    assert_eq!(log_after(&mut app, 1000), [SPEED_LINE, COUNT_LINE]);
    assert!(change_state(&mut app, |state| state.remove_filter(&COUNT)));
    assert!(!change_state(&mut app, |state| state.remove_filter(&COUNT)));
    let messages = log_after(&mut app, 1000);
    assert!(messages.len() == 1 && messages[0].contains("speed: "));

    change_state(&mut app, LogDiagnosticsState::clear_filter);
    assert!(log_after(&mut app, 1000).is_empty());
    change_state(&mut app, |state| state.extend_filter([SPEED, COUNT]));
    assert_eq!(log_after(&mut app, 1000).len(), 2);
    change_state(&mut app, LogDiagnosticsState::enable_filtering);
    assert!(log_after(&mut app, 1000).is_empty());
}

#[test]
fn filter_starts_with_the_first_path() {
    let mut app = app(LogDiagnosticsPlugin::default());
    assert!(!change_state(&mut app, |state| state.remove_filter(&COUNT)));
    change_state(&mut app, LogDiagnosticsState::clear_filter);
    assert_eq!(log_after(&mut app, 1000).len(), 2);
    assert!(change_state(&mut app, |state| state.add_filter(COUNT)));
    assert_eq!(log_after(&mut app, 1000), [COUNT_LINE]);
    change_state(&mut app, LogDiagnosticsState::disable_filtering);
    assert_eq!(log_after(&mut app, 1000).len(), 2);
    change_state(&mut app, |state| state.extend_filter([COUNT]));
    assert_eq!(log_after(&mut app, 1000), [COUNT_LINE]);
}

#[test]
fn debug_logs_everything_about_a_diagnostic() {
    let mut app = app(LogDiagnosticsPlugin {
        debug: true,
        ..LogDiagnosticsPlugin::filtered(HashSet::from([SPEED]))
    });
    assert!(log_after(&mut app, 900).is_empty());
    let messages = log_after(&mut app, 200);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].starts_with("DEBUG") && messages[0].contains("history: ["));
}
