//! Tests of the diagnostics, and of the plugins that measure and log them.

mod diagnostic;
mod log_plugin;
mod plugins;
#[cfg(feature = "sysinfo_plugin")]
mod system_information;

extern crate std;

use crate::{Diagnostic, DiagnosticMeasurement, DiagnosticPath, DiagnosticsStore};
use alloc::{format, string::String, vec::Vec};
use bevy_app::App;
use bevy_platform::time::Instant;
use core::time::Duration;
use log::{LevelFilter, Log, Metadata, Record};
use std::{cell::RefCell, sync::Once, thread_local};

thread_local! {
    static MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps what each thread logs, so that tests don't see each other's messages.
struct Collector;

impl Log for Collector {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let message = format!("{} {}: {}", record.level(), record.target(), record.args());
        MESSAGES.with_borrow_mut(|messages| messages.push(message));
    }

    fn flush(&self) {}
}

/// Runs `code`, and returns what this thread logged meanwhile, as "LEVEL target: message".
fn logged(code: impl FnOnce()) -> Vec<String> {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&Collector).unwrap();
        log::set_max_level(LevelFilter::Trace);
    });
    MESSAGES.take();
    code();
    MESSAGES.take()
}

/// Adds measurements that are `seconds` apart.
fn measure(diagnostic: &mut Diagnostic, seconds: f64, values: &[f64]) {
    let start = match diagnostic.measurement() {
        Some(last) => last.time + Duration::from_secs_f64(seconds),
        None => Instant::now(),
    };
    for (index, value) in values.iter().enumerate() {
        diagnostic.add_measurement(DiagnosticMeasurement {
            time: start + Duration::from_secs_f64(seconds) * index as u32,
            value: *value,
        });
    }
}

/// The latest value of a diagnostic in the app.
fn value(app: &App, path: &DiagnosticPath) -> Option<f64> {
    let store = app.world().resource::<DiagnosticsStore>();
    store.get(path).unwrap().value()
}
