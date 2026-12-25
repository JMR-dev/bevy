//! What can go wrong in a frame, as values that a test can read.

use core::fmt::{self, Display, Formatter};

/// One thing that went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// `wgpu` refused a call. Holds its message.
    Wgpu(String),
    /// An error was logged while the frame ran. Holds its message. Bevy's
    /// passes only log it when a draw function fails.
    ErrorLogged(String),
    /// A pipeline can't be created, usually because its shader doesn't compile.
    Pipeline {
        /// The pipeline's label, or a placeholder if it has none.
        label: String,
        /// Why it failed.
        error: String,
        /// Each stage's shader file and the defs that were set for it.
        shaders: Vec<String>,
    },
    /// An asset that something asked the asset server for didn't load: a
    /// shader that doesn't parse, or a file that a plugin no longer embeds.
    AssetLoad {
        /// The asset's path.
        path: String,
        /// Why it failed.
        error: String,
    },
    /// The app asked to exit, as Bevy does after it lost the device.
    Exit(String),
    /// The render schedule didn't run in this frame, so nothing was checked.
    NotRendered,
    /// Pipelines or assets weren't ready when the time to wait ran out.
    StillWaiting(Vec<String>),
    /// The time to wait ran out while nothing was waited for, but the
    /// renderer hadn't stayed quiet for long enough: a frame still brought
    /// new pipelines, or too few frames had run.
    NotQuiet {
        /// How many pipelines there were before the last frame. `None` if
        /// only one frame ran.
        pipelines_before: Option<usize>,
        /// How many pipelines there were after the last frame.
        pipelines: usize,
        /// How many frames in a row had changed nothing.
        quiet_frames: usize,
    },
}

impl Display for Problem {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Wgpu(message) => write!(f, "wgpu reported: {message}"),
            Problem::ErrorLogged(message) => write!(f, "an error was logged: {message}"),
            Problem::Pipeline {
                label,
                error,
                shaders,
            } => {
                let shaders = shaders.join("\n  ");
                write!(
                    f,
                    "the pipeline `{label}` can't be created: {error}\n  {shaders}"
                )
            }
            Problem::AssetLoad { path, error } => write!(f, "`{path}` didn't load: {error}"),
            Problem::Exit(exit) => write!(f, "the app asked to exit: {exit}"),
            Problem::NotRendered => write!(f, "the render schedule didn't run"),
            Problem::StillWaiting(names) => write!(f, "still waiting for: {}", names.join(", ")),
            Problem::NotQuiet {
                pipelines_before,
                pipelines,
                quiet_frames,
            } => {
                let before = pipelines_before.map_or_else(
                    || "this was the first frame".to_string(),
                    |count| format!("{count} before it"),
                );
                write!(
                    f,
                    "nothing is waited for, but the renderer didn't stay quiet: {pipelines} \
                    pipelines after the last frame, {before}, {quiet_frames} quiet frames in a row"
                )
            }
        }
    }
}

/// Everything that went wrong in the frames of one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderFailure(pub Vec<Problem>);

impl RenderFailure {
    /// Returns an error if there are problems.
    pub(crate) fn check(problems: Vec<Problem>) -> Result<(), Self> {
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Self(problems))
        }
    }

    /// Whether `wgpu` reported an error that contains `text`.
    pub fn has_wgpu_error(&self, text: &str) -> bool {
        self.0
            .iter()
            .any(|problem| matches!(problem, Problem::Wgpu(message) if message.contains(text)))
    }

    /// Whether an error was logged whose message contains `text`.
    pub fn has_logged_error(&self, text: &str) -> bool {
        self.0.iter().any(
            |problem| matches!(problem, Problem::ErrorLogged(message) if message.contains(text)),
        )
    }

    /// Whether a pipeline whose label contains `label` failed with an error that contains `text`.
    pub fn has_pipeline_error(&self, label: &str, text: &str) -> bool {
        self.0.iter().any(|problem| {
            matches!(problem, Problem::Pipeline { label: failed, error, .. }
                if failed.contains(label) && error.contains(text))
        })
    }
}

impl Display for RenderFailure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "rendering failed:")?;
        for problem in &self.0 {
            writeln!(f, "- {problem}")?;
        }
        Ok(())
    }
}

impl core::error::Error for RenderFailure {}
