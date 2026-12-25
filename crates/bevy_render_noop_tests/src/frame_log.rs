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

/// The first word of the line of a draw whose counts follow in the line:
/// first the vertices or indices, then the instances.
const DIRECT_DRAWS: [&str; 2] = ["RenderPass::draw", "RenderPass::draw_indexed"];

/// The first word of the line of a command that is followed by its three
/// numbers of work groups.
const DISPATCHES: [&str; 2] = ["ComputePass::dispatch", "RenderPass::draw_mesh_tasks"];

/// The first word of the line of a command that takes its counts from a
/// buffer on the GPU, so that the line doesn't have them.
const INDIRECT_DRAWS: [&str; 3] = [
    "RenderPass::draw_indirect",
    "RenderPass::multi_draw_indirect_count",
    "ComputePass::dispatch_indirect",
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
                instances: 0,
            });
        } else if let Some(instances) = instances_drawn(line) {
            let pass = self.passes.last_mut();
            let pass = pass.expect("wgpu logs a pass before the draws of it");
            pass.draws += 1;
            pass.instances += instances;
        }
    }
}

fn pass_label(line: &str) -> Option<&str> {
    PASS_STARTS
        .iter()
        .find_map(|start| line.strip_prefix(start)?.strip_suffix(AFTER_LABEL))
}

/// How many instances the command of a log line draws that can be counted,
/// if the command draws at all.
///
/// `None` for a line that is no draw, for a direct draw without vertices or
/// without instances, and for a dispatch of no work group. An indirect draw
/// has its counts in a buffer on the GPU. It is taken as a draw of something,
/// with no instance that could be counted.
///
/// # Panics
///
/// If the line of a direct draw doesn't have its two counts, which means that
/// `wgpu` words these lines in a new way.
fn instances_drawn(line: &str) -> Option<usize> {
    let (command, counts) = line.split_once(' ').unwrap_or((line, ""));
    let counts = numbers_in(counts);
    if DIRECT_DRAWS.contains(&command) {
        let [vertices, instances, ..] = counts[..] else {
            panic!("wgpu logs the counts of a direct draw, but not in `{line}`");
        };
        (vertices > 0 && instances > 0).then_some(instances)
    } else if DISPATCHES.contains(&command) {
        let has_work = !counts.is_empty() && counts.iter().all(|&count| count > 0);
        has_work.then_some(0)
    } else if INDIRECT_DRAWS.contains(&command) {
        Some(0)
    } else {
        None
    }
}

/// The numbers of a text, whatever stands between them.
fn numbers_in(text: &str) -> Vec<usize> {
    text.split(|character: char| !character.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
        .collect()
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

#[cfg(test)]
mod tests {
    use super::instances_drawn;

    #[test]
    fn a_direct_draw_counts_with_its_instances() {
        assert_eq!(instances_drawn("RenderPass::draw 3 1 0 0"), Some(1));
        assert_eq!(
            instances_drawn("RenderPass::draw_indexed 36 2 0 0 7"),
            Some(2)
        );
    }

    #[test]
    fn a_direct_draw_of_nothing_is_no_draw() {
        assert_eq!(instances_drawn("RenderPass::draw 3 0 0 0"), None);
        assert_eq!(instances_drawn("RenderPass::draw_indexed 0 2 0 0 0"), None);
    }

    #[test]
    fn a_dispatch_counts_unless_a_number_of_work_groups_is_zero() {
        assert_eq!(instances_drawn("ComputePass::dispatch [8, 8, 1]"), Some(0));
        assert_eq!(instances_drawn("ComputePass::dispatch [0, 1, 1]"), None);
    }

    #[test]
    fn an_indirect_draw_counts_without_instances() {
        let line = "RenderPass::draw_indirect (family:DrawIndexed) Buffer with 'batches' label 0 4";
        assert_eq!(instances_drawn(line), Some(0));
        assert_eq!(instances_drawn("ComputePass::dispatch_indirect"), Some(0));
    }

    #[test]
    fn other_commands_are_no_draws() {
        assert_eq!(instances_drawn("RenderPass::set_stencil_reference 1"), None);
    }
}
