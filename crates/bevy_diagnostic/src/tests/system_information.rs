//! Every computer gives other values, so these tests check what holds for all of them.

use crate::{
    DiagnosticPath, DiagnosticsPlugin, DiagnosticsStore, SystemInfo,
    SystemInformationDiagnosticsPlugin as Plugin,
};
use bevy_app::{App, TaskPoolPlugin};

const PATHS: [DiagnosticPath; 4] = [
    Plugin::SYSTEM_CPU_USAGE,
    Plugin::SYSTEM_MEM_USAGE,
    Plugin::PROCESS_CPU_USAGE,
    Plugin::PROCESS_MEM_USAGE,
];

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), DiagnosticsPlugin, Plugin));
    app
}

#[cfg(all(
    any(
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        target_os = "macos"
    ),
    not(feature = "dynamic_linking"),
    feature = "std",
))]
mod supported {
    use super::*;
    use crate::tests::{
        std::{thread, time::Instant},
        value,
    };
    use core::time::Duration;

    /// Runs frames until there are two measurements. A task takes them, at most every 200 ms, and
    /// may do so on another thread. The limit is only there for the case that none ever comes.
    #[test]
    fn usage_is_a_share_of_what_the_system_has() {
        let mut app = app();
        let start = Instant::now();
        app.update();
        let count = |app: &App| {
            let store = app.world().resource::<DiagnosticsStore>();
            store.get(&Plugin::PROCESS_MEM_USAGE).unwrap().history_len()
        };
        while count(&app) < 2 {
            assert!(start.elapsed() < Duration::from_secs(60), "No measurement");
            thread::sleep(Duration::from_millis(10));
            app.update();
        }
        let [system_cpu, system_memory, process_cpu, process_memory] =
            PATHS.map(|path| value(&app, &path).unwrap());
        // Rounding may add a little to a computer that is fully busy.
        for percentage in [system_cpu, system_memory, process_cpu] {
            assert!((0.0..=100.5).contains(&percentage), "{percentage}%");
        }
        // The system uses some memory. A sandbox on macOS may hide what the process does.
        assert!(system_memory > 0.0);
        assert!((0.0..1024.0).contains(&process_memory), "{process_memory}");

        let store = app.world().resource::<DiagnosticsStore>();
        let suffixes = PATHS.map(|path| store.get(&path).unwrap().suffix.clone());
        assert_eq!(suffixes, ["%", "%", "%", "GiB"]);
    }

    #[test]
    fn system_info_has_a_unit_for_the_memory() {
        let app = app();
        let info = app.world().resource::<SystemInfo>();
        let memory = info.memory.strip_suffix(" GiB").unwrap();
        assert!(memory.parse::<f64>().unwrap() > 0.0);
        assert!(!info.os.is_empty() && !info.kernel.is_empty());
        let cores = info.core_count.parse::<u32>();
        assert!(cores.is_ok_and(|cores| cores > 0) || info.core_count == "not available");
    }
}

#[cfg(not(all(
    any(
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        target_os = "macos"
    ),
    not(feature = "dynamic_linking"),
    feature = "std",
)))]
#[test]
fn unsupported_system_is_unknown() {
    let mut app = app();
    app.update();
    let info = app.world().resource::<SystemInfo>();
    for text in [
        &info.os,
        &info.kernel,
        &info.cpu,
        &info.core_count,
        &info.memory,
    ] {
        assert_eq!(text, "Unknown");
    }
    let store = app.world().resource::<DiagnosticsStore>();
    assert!(PATHS.iter().all(|path| store.get(path).is_none()));
}
