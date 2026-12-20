//! Draws a triangle on a cleared background with the experimental native Vulkan backend.
//!
//! Environment variables:
//! - `BEVY_VULKAN_PRESENT_MODE`: `fifo` (default), `fifo_relaxed`, `mailbox` or `immediate`.
//! - `BEVY_VULKAN_ADAPTER_NAME`: lowercase substring of the device name to prefer.
//!
//! For scripted checks, each counted in main-world updates:
//! - `EXIT_AFTER_FRAMES`: exit cleanly after this many updates.
//! - `RESIZE_EVERY_FRAMES`: switch the window between two sizes this often.
//! - `MINIMIZE_AT_FRAME`: minimize the window at this update, and restore it 120 updates later.
//!
//! In debug builds the process exits with failure if the validation layer reported errors.

use std::process::ExitCode;

use bevy_a11y::AccessibilityPlugin;
use bevy_app::{App, AppExit, TaskPoolPlugin, Update};
use bevy_asset::AssetPlugin;
use bevy_ecs::prelude::*;
use bevy_input::InputPlugin;
use bevy_log::{error, info, LogPlugin};
use bevy_vulkan::VulkanPlugin;
use bevy_window::{PrimaryWindow, Window, WindowPlugin};
use bevy_winit::WinitPlugin;

/// Updates a scripted minimize lasts before the window is restored.
const MINIMIZED_FRAMES: u32 = 120;

fn main() -> ExitCode {
    let vulkan = VulkanPlugin::default();
    let validation_log = vulkan.validation_log.clone();
    let exit = App::new()
        .add_plugins((
            TaskPoolPlugin::default(),
            LogPlugin::default(),
            InputPlugin,
            WindowPlugin {
                primary_window: Some(Window {
                    title: "bevy_vulkan triangle".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            AccessibilityPlugin,
            AssetPlugin::default(),
            WinitPlugin::default(),
            // Must come after `WinitPlugin`, which provides the display handle.
            vulkan,
        ))
        .insert_resource(Script::from_env())
        .add_systems(Update, run_script)
        .run();

    // The App, and with it every Vulkan object, has been dropped by now.
    let validation_errors = validation_log.error_count();
    if cfg!(debug_assertions) && validation_errors > 0 {
        error!("Exiting with failure: {validation_errors} Vulkan validation error(s)");
        return ExitCode::FAILURE;
    }
    if exit.is_error() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Optional scripted actions, read from the environment.
#[derive(Resource)]
struct Script {
    frame: u32,
    exit_after: Option<u32>,
    resize_every: Option<u32>,
    minimize_at: Option<u32>,
}

impl Script {
    fn from_env() -> Self {
        Self {
            frame: 0,
            exit_after: env_frames("EXIT_AFTER_FRAMES"),
            resize_every: env_frames("RESIZE_EVERY_FRAMES").filter(|&every| every > 0),
            minimize_at: env_frames("MINIMIZE_AT_FRAME"),
        }
    }
}

fn env_frames(name: &str) -> Option<u32> {
    let value = std::env::var(name).ok()?;
    let parsed = value.parse().ok();
    if parsed.is_none() {
        error!("Ignoring {name}={value:?}: not a frame count");
    }
    parsed
}

fn run_script(
    mut script: ResMut<Script>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    script.frame += 1;
    let frame = script.frame;
    if let Some(every) = script.resize_every
        && frame.is_multiple_of(every)
    {
        let (width, height) = if (frame / every).is_multiple_of(2) {
            (1280.0, 720.0)
        } else {
            (960.0, 540.0)
        };
        info!("Script: resizing to {width}x{height} at update {frame}");
        window.resolution.set(width, height);
    }
    if let Some(at) = script.minimize_at {
        if frame == at {
            info!("Script: minimizing at update {frame}");
            window.set_minimized(true);
        } else if frame == at + MINIMIZED_FRAMES {
            info!("Script: restoring at update {frame}");
            window.set_minimized(false);
        }
    }
    if script.exit_after == Some(frame) {
        info!("Script: exiting at update {frame}");
        exit.write(AppExit::Success);
    }
}
