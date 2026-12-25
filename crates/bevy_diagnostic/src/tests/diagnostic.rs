use super::{measure, value};
use crate::{Diagnostic, DiagnosticPath, Diagnostics, DiagnosticsStore, RegisterDiagnostic};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use bevy_app::{App, SubApp, Update};
use bevy_ecs::{
    schedule::IntoScheduleConfigs,
    system::{If, ResMut},
};
use bevy_platform::hash::PassHash;
use core::{hash::BuildHasher, time::Duration};

const FIRST: DiagnosticPath = DiagnosticPath::const_new("test/first");
const SECOND: DiagnosticPath = DiagnosticPath::const_new("test/second");

#[test]
fn path_is_joined_from_its_components() {
    let path = DiagnosticPath::from_components(["test", "first"]);
    assert_eq!(path, FIRST);
    assert_ne!(path, SECOND);
    assert_eq!(path.as_str(), "test/first");
    assert_eq!(path.to_string(), "test/first");
    assert!(path.components().eq(["test", "first"]));
    assert_eq!(String::from(path), "test/first");
}

/// The value is a test vector for 64-bit FNV-1a by its authors, from
/// <http://www.isthe.com/chongo/src/fnv/test_fnv.c>.
#[test]
fn path_has_the_same_hash_however_it_is_made() {
    for path in [
        DiagnosticPath::new("foobar"),
        DiagnosticPath::const_new("foobar"),
    ] {
        assert_eq!(PassHash.hash_one(&path), 0x8594_4171_f739_67e8);
    }
}

#[cfg(debug_assertions)]
#[test]
fn path_without_the_required_form_panics() {
    use super::std::panic::catch_unwind;

    for path in ["", "/first", "first/", "test//first"] {
        assert!(catch_unwind(|| DiagnosticPath::new(path)).is_err());
    }
}

#[test]
fn history_keeps_the_latest_values() {
    let mut diagnostic = Diagnostic::new(FIRST)
        .with_max_history_length(3)
        .with_suffix("ms");
    assert_eq!(diagnostic.path(), &FIRST);
    assert_eq!(diagnostic.suffix, "ms");
    assert_eq!(diagnostic.get_max_history_length(), 3);
    assert_eq!((diagnostic.average(), diagnostic.smoothed()), (None, None));

    measure(&mut diagnostic, 2.0, &[10.0]);
    assert_eq!(diagnostic.duration(), None);
    measure(&mut diagnostic, 2.0, &[20.0, 3.0, 5.0, 13.0]);
    assert_eq!(diagnostic.history_len(), 3);
    assert!(diagnostic.values().eq(&[3.0, 5.0, 13.0]));
    let measured: Vec<_> = diagnostic.measurements().map(|m| m.value).collect();
    assert_eq!(measured, [3.0, 5.0, 13.0]);
    assert_eq!(diagnostic.value(), Some(13.0));
    assert_eq!(diagnostic.average(), Some(7.0));
    assert_eq!(diagnostic.duration(), Some(Duration::from_secs(4)));
}

/// The plugin for frame times uses this for the number of frames.
#[test]
fn history_without_length_keeps_only_the_latest_value() {
    let mut diagnostic = Diagnostic::new(FIRST).with_max_history_length(0);
    measure(&mut diagnostic, 1.0, &[4.0, f64::NAN, 9.0]);
    assert!(diagnostic.values().eq(&[9.0]));
    assert_eq!(diagnostic.average(), Some(9.0));
}

#[test]
fn average_is_that_of_the_finite_values() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let average = |length, values: &[f64]| {
            let mut diagnostic = Diagnostic::new(FIRST).with_max_history_length(length);
            measure(&mut diagnostic, 1.0, values);
            diagnostic.average()
        };
        assert_eq!(average(3, &[10.0, bad, 10.0]), Some(10.0));
        assert_eq!(average(3, &[2.0, bad]), Some(2.0));
        assert_eq!(average(3, &[bad, bad]), None);
        // The finite value has left the history, and comes back.
        assert_eq!(average(2, &[10.0, bad, bad]), None);
        assert_eq!(average(2, &[10.0, bad, bad, 6.0]), Some(6.0));
        for length in [0, 1] {
            assert_eq!(average(length, &[10.0, bad]), None);
            assert_eq!(average(length, &[10.0, bad, 6.0]), Some(6.0));
        }
    }
}

#[test]
fn average_recovers_from_a_value_that_is_not_a_number() {
    let mut diagnostic = Diagnostic::new(FIRST).with_max_history_length(2);
    measure(&mut diagnostic, 1.0, &[4.0, f64::NAN, 2.0, 6.0]);
    assert_eq!(diagnostic.average(), Some(4.0));
    assert_eq!(diagnostic.smoothed(), Some(6.0));
}

#[test]
fn average_recovers_from_an_infinite_value() {
    for smoothing_factor in [0.0, 0.5] {
        let mut diagnostic = Diagnostic::new(FIRST)
            .with_max_history_length(2)
            .with_smoothing_factor(smoothing_factor);
        measure(&mut diagnostic, 1.0, &[8.0, f64::INFINITY, 2.0, 6.0]);
        assert_eq!(diagnostic.average(), Some(4.0));
        assert_eq!(diagnostic.smoothed(), Some(6.0));
    }
}

/// The documentation of `with_smoothing_factor` says that values further apart than the factor
/// aren't smoothed, and closer ones the more, the closer they are. Worked out by hand, a value that
/// comes after four fifths of the factor moves the result by four fifths of the difference: from 10
/// to 18 and to 19.6. After one fifth, it's 12 and 13.6.
#[test]
fn values_in_quick_succession_are_smoothed() {
    let smoothed = |seconds| {
        let mut diagnostic = Diagnostic::new(FIRST).with_smoothing_factor(0.5);
        // The third is compared with the second, which is as close, and not with the first.
        measure(&mut diagnostic, seconds, &[10.0, 20.0, 20.0]);
        diagnostic.smoothed().unwrap()
    };
    assert_eq!(smoothed(0.6), 20.0);
    let (close, closer) = (smoothed(0.4), smoothed(0.1));
    assert!((close - 19.6).abs() < 1e-6, "{close}");
    assert!((closer - 13.6).abs() < 1e-6, "{closer}");
}

/// The values are 0.1 s apart, which is a fifth of the factor. So 20 moves the result from 10 to 12
/// if it comes right after, and to 14 if there is another value in between.
#[test]
fn smoothing_goes_on_from_the_latest_finite_value() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let smoothed = |length, values: &[f64]| {
            let mut diagnostic = Diagnostic::new(FIRST)
                .with_max_history_length(length)
                .with_smoothing_factor(0.5);
            measure(&mut diagnostic, 0.1, values);
            diagnostic.smoothed()
        };
        assert_eq!(smoothed(5, &[bad, bad]), None);
        assert_eq!(smoothed(5, &[bad, 10.0]), Some(10.0));
        let gap = smoothed(5, &[10.0, bad, 20.0]).unwrap();
        assert!((gap - 14.0).abs() < 1e-6, "{gap}");

        // The finite value has left the history, so the next one starts anew.
        assert_eq!(smoothed(2, &[10.0, bad, bad]), Some(10.0));
        assert_eq!(smoothed(2, &[10.0, bad, bad, 20.0]), Some(20.0));
        for length in [0, 1] {
            assert_eq!(smoothed(length, &[bad]), None);
            assert_eq!(smoothed(length, &[10.0, bad, 20.0]), Some(20.0));
            let next = smoothed(length, &[10.0, 20.0]).unwrap();
            assert!((next - 12.0).abs() < 1e-6, "{next}");
        }
    }
}

#[test]
fn cleared_history_leaves_no_value_behind() {
    let mut diagnostic = Diagnostic::new(FIRST);
    measure(&mut diagnostic, 0.01, &[10.0, 20.0]);
    diagnostic.clear_history();
    assert_eq!((diagnostic.average(), diagnostic.smoothed()), (None, None));
    measure(&mut diagnostic, 0.01, &[f64::NAN]);
    assert_eq!((diagnostic.average(), diagnostic.smoothed()), (None, None));
    measure(&mut diagnostic, 0.01, &[5.0]);
    assert_eq!(diagnostic.average(), Some(5.0));
    assert_eq!(diagnostic.smoothed(), Some(5.0));
}

#[test]
fn store_hands_out_measurements_of_enabled_diagnostics() {
    let mut store = DiagnosticsStore::default();
    store.add(Diagnostic::new(FIRST));
    store.add(Diagnostic::new(SECOND));
    for (diagnostic, value) in store.iter_mut().zip([1.0, 1.0]) {
        measure(diagnostic, 1.0, &[value]);
    }
    assert_eq!(store.iter().count(), 2);
    assert_eq!(store.get_measurement(&FIRST).unwrap().value, 1.0);
    store.get_mut(&FIRST).unwrap().is_enabled = false;
    assert!(store.get_measurement(&FIRST).is_none());
    assert!(store.get_measurement(&SECOND).is_some());
    assert!(store.get(&DiagnosticPath::new("other")).is_none());
}

/// Clocks with a low resolution, as in browsers, can give two frames the same time.
#[test]
fn values_at_the_same_time_are_not_smoothed_without_a_factor() {
    let mut diagnostic = Diagnostic::new(FIRST).with_smoothing_factor(0.0);
    measure(&mut diagnostic, 0.0, &[10.0, 20.0]);
    assert_eq!(diagnostic.smoothed(), Some(20.0));
    measure(&mut diagnostic, 1.0, &[30.0]);
    assert_eq!(diagnostic.smoothed(), Some(30.0));
}

fn measure_both(mut diagnostics: Diagnostics) {
    diagnostics.add_measurement(&FIRST, || 1.0);
    diagnostics.add_measurement(&SECOND, || unreachable!("it's disabled"));
}

#[test]
fn system_measures_only_what_is_enabled() {
    let mut app = App::new();
    let mut disabled = Diagnostic::new(SECOND);
    disabled.is_enabled = false;
    app.register_diagnostic(Diagnostic::new(FIRST))
        .register_diagnostic(disabled)
        .add_systems(Update, measure_both);
    app.update();
    assert_eq!(value(&app, &FIRST), Some(1.0));
    assert_eq!(value(&app, &SECOND), None);
}

#[test]
fn measurement_is_dropped_if_its_diagnostic_is_gone() {
    let mut app = App::new();
    let forget = |mut store: ResMut<DiagnosticsStore>| *store = DiagnosticsStore::default();
    app.register_diagnostic(Diagnostic::new(FIRST))
        .add_systems(Update, (measure_both, forget).chain_ignore_deferred());
    app.update();
    let store = app.world().resource::<DiagnosticsStore>();
    assert_eq!(store.iter().count(), 0);
}

#[test]
fn optional_diagnostics_need_no_store() {
    let mut app = App::new();
    app.add_systems(Update, |diagnostics: If<Diagnostics>| {
        measure_both(diagnostics.0);
    });
    app.update();
    app.register_diagnostic(Diagnostic::new(FIRST));
    app.update();
    assert_eq!(value(&app, &FIRST), Some(1.0));
}

#[test]
fn sub_app_has_diagnostics_of_its_own() {
    let mut sub_app = SubApp::new();
    sub_app.register_diagnostic(Diagnostic::new(FIRST));
    let store = sub_app.world().resource::<DiagnosticsStore>();
    assert!(store.get(&FIRST).is_some());
}
