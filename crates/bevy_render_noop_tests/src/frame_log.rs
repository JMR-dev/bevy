//! What an app did, heard from the logs of `wgpu` and of Bevy.
//!
//! The noop backend throws every command away, and neither `wgpu` nor Bevy
//! counts passes or draws. But `wgpu` logs each pass and each draw when it
//! turns an encoder into a command buffer, and Bevy logs an error when a draw
//! function fails. So the harness listens to both logs while a frame runs.
//! It also listens while the plugins are finished, since a plugin that gives
//! up on a device only says so in a warning.
//!
//! A log line doesn't say which app it belongs to, and the apps of tests that
//! run side by side share one task pool, so that a system of one app can run
//! on the thread of another test. For that reason only one app works at a
//! time in a test process. All its systems then run on the thread that drives
//! it, and what that thread logs meanwhile is what the app did.

use core::{cell::RefCell, fmt::Debug};
use std::sync::{Mutex, Once, PoisonError};

use tracing::{
    field::{Field, Visit},
    span, Event, Level, Metadata, Subscriber,
};

use crate::passes::EncodedPass;

/// The start of the log target of every module in which `wgpu` encodes commands.
const WGPU_COMMANDS: &str = "wgpu_core::command";

/// How `wgpu` starts the line of a pass, up to the pass's label.
const PASS_STARTS: [&str; 2] = [
    "Begin encoding render pass with '",
    "Begin encoding compute pass with '",
];

/// What follows the label in that line.
const AFTER_LABEL: &str = "' label";

/// How `wgpu` starts the line of each command that draws or, in a compute
/// pass, dispatches work.
const DRAW_STARTS: [&str; 3] = [
    "RenderPass::draw",
    "RenderPass::multi_draw",
    "ComputePass::dispatch",
];

/// Held by the one app that works.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

static LISTEN: Once = Once::new();

static WGPU_LOG: WgpuLog = WgpuLog;

thread_local! {
    /// What this thread heard since it began to listen. `None` while it doesn't.
    static HEARD: RefCell<Option<Heard>> = const { RefCell::new(None) };
}

/// What one thread logged while it had the renderers of the process to itself.
#[derive(Debug, Default)]
pub(crate) struct Heard {
    /// The passes that `wgpu` encoded, in the order in which it did.
    pub(crate) passes: Vec<EncodedPass>,
    /// The messages that were logged as errors.
    pub(crate) errors: Vec<String>,
    /// The messages that Bevy logged as warnings.
    pub(crate) warnings: Vec<String>,
}

impl Heard {
    fn note_command(&mut self, line: &str) {
        if let Some(label) = pass_label(line) {
            self.passes.push(EncodedPass {
                label: label.to_string(),
                draws: 0,
            });
        } else if DRAW_STARTS.iter().any(|start| line.starts_with(start)) {
            let pass = self.passes.last_mut();
            pass.expect("wgpu logs a pass before the draws of it").draws += 1;
        }
    }
}

fn pass_label(line: &str) -> Option<&str> {
    PASS_STARTS
        .iter()
        .find_map(|start| line.strip_prefix(start)?.strip_suffix(AFTER_LABEL))
}

/// Runs `work` while no other app of this process works, and returns what
/// this thread logged meanwhile.
///
/// # Panics
///
/// If the test process already has a logger of its own, since then the
/// harness can't hear anything.
pub(crate) fn listen_during(work: impl FnOnce()) -> Heard {
    LISTEN.call_once(install_listeners);
    // The lock guards no data, so a test that panicked while it held the lock
    // left nothing behind that is half done.
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    HEARD.set(Some(Heard::default()));
    work();
    HEARD
        .take()
        .expect("this thread began to listen just above")
}

fn install_listeners() {
    log::set_logger(&WGPU_LOG).expect("a test of the renderer installs no logger of its own");
    log::set_max_level(log::LevelFilter::Trace);
    tracing::subscriber::set_global_default(BevyLog)
        .expect("a test of the renderer installs no log subscriber of its own");
}

fn hear(note: impl FnOnce(&mut Heard)) {
    HEARD.with_borrow_mut(|heard| {
        if let Some(heard) = heard {
            note(heard);
        }
    });
}

/// Takes what `wgpu` logs through the `log` crate.
struct WgpuLog;

impl log::Log for WgpuLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() == log::Level::Error || metadata.target().starts_with(WGPU_COMMANDS)
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = record.args().to_string();
        if record.level() == log::Level::Error {
            hear(|heard| heard.errors.push(line));
        } else {
            hear(|heard| heard.note_command(&line));
        }
    }

    fn flush(&self) {}
}

/// Takes what Bevy logs through the `tracing` crate.
struct BevyLog;

impl Subscriber for BevyLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let level = *metadata.level();
        metadata.is_event() && (level == Level::ERROR || level == Level::WARN)
    }

    fn event(&self, event: &Event<'_>) {
        let mut message = Message::default();
        event.record(&mut message);
        let is_error = *event.metadata().level() == Level::ERROR;
        hear(|heard| {
            let kind = if is_error {
                &mut heard.errors
            } else {
                &mut heard.warnings
            };
            kind.push(message.0);
        });
    }

    // No span is ever enabled, so the methods for spans have nothing to do.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

    fn enter(&self, _: &span::Id) {}

    fn exit(&self, _: &span::Id) {}
}

/// The text of a log event, without its other fields.
#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}
