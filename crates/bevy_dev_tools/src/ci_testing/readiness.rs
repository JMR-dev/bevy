//! Makes the events of a [`CiTestingConfig`] wait until the app has loaded and compiled all it needs.

use bevy_app::{prelude::*, AppExit};
use bevy_asset::{AssetServer, UntypedAssetId};
use bevy_diagnostic::{update_frame_count, FrameCount};
use bevy_ecs::prelude::*;
use bevy_platform::time::Instant;
use bevy_render::{
    render_resource::PipelineCache,
    view::screenshot::{Captured, Screenshot},
    ExtractSchedule, MainWorld, RenderApp,
};
use bevy_time::{TimeSystems, TimeUpdateStrategy};
use core::time::Duration;
use tracing::error;

use super::CiTestingConfig;

/// How many frames in a row nothing must be pending. After a file has loaded, it takes a few until
/// its scene has spawned and the renderer has asked for the pipelines.
pub(super) const SETTLED_FRAMES: u32 = 10;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<PendingPipelines>()
        .init_resource::<Waiting>()
        .add_systems(First, wait_until_ready.before(TimeSystems))
        .add_systems(
            Last,
            hold_frame_count
                .after(update_frame_count)
                .run_if(is_waiting),
        );
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(ExtractSchedule, count_pending_pipelines);
    }
}

/// Whether the app isn't ready in this frame.
#[derive(Resource, Default)]
pub(super) struct Waiting(bool);

pub(super) fn is_waiting(waiting: Option<Res<Waiting>>) -> bool {
    waiting.is_some_and(|waiting| waiting.0)
}

/// Undoes the count of this frame. Temporal effects depend on it, and the frames of events have to
/// stay in step with it.
fn hold_frame_count(mut frame_count: ResMut<FrameCount>) {
    frame_count.0 = frame_count.0.wrapping_sub(1);
}

/// How many pipelines the renderer had not compiled after its last frame.
#[derive(Resource, Default)]
struct PendingPipelines(usize);

fn count_pending_pipelines(
    mut main_world: ResMut<MainWorld>,
    pipelines: Option<Res<PipelineCache>>,
) {
    let count = pipelines.map_or(0, |pipelines| pipelines.waiting_pipelines().count());
    main_world.resource_mut::<PendingPipelines>().0 = count;
}

/// How long the app has been waiting or ready.
#[derive(Default)]
struct Progress {
    settled_frames: u32,
    waiting_since: Option<Instant>,
}

fn wait_until_ready(
    mut progress: Local<Progress>,
    mut waiting: ResMut<Waiting>,
    config: Res<CiTestingConfig>,
    mut time: ResMut<TimeUpdateStrategy>,
    mut exit: MessageWriter<AppExit>,
    asset_server: Option<Res<AssetServer>>,
    pipelines: Res<PendingPipelines>,
    screenshots: Query<(), (With<Screenshot>, Without<Captured>)>,
) {
    let Some(timeout) = config.setup.ready_timeout else {
        return;
    };
    let pending = Pending {
        assets: asset_server
            .as_deref()
            .map_or_else(Vec::new, loading_assets),
        pipelines: pipelines.0,
        screenshots: screenshots.count(),
    };
    if pending.assets.is_empty() && pending.pipelines == 0 {
        progress.settled_frames += 1;
    } else {
        progress.settled_frames = 0;
    }

    let ready = progress.settled_frames > SETTLED_FRAMES && pending.screenshots == 0;
    waiting.0 = !ready;
    if let Some(frame_time) = config.setup.fixed_frame_time {
        *time = TimeUpdateStrategy::ManualDuration(if ready {
            Duration::from_secs_f32(frame_time)
        } else {
            Duration::ZERO
        });
    }
    if ready {
        progress.waiting_since = None;
        return;
    }

    let waited = progress
        .waiting_since
        .get_or_insert_with(Instant::now)
        .elapsed();
    if !pending.is_empty() && waited > Duration::from_secs_f32(timeout) {
        error!("Not ready after {timeout} s. {pending}");
        exit.write(AppExit::error());
    }
}

/// The paths of all assets that are loading. An asset without a path is named by its id.
fn loading_assets(asset_server: &AssetServer) -> Vec<String> {
    let name = |id: UntypedAssetId| match asset_server.get_path(id) {
        Some(path) => path.to_string(),
        None => id.to_string(),
    };
    asset_server.loading_ids().into_iter().map(name).collect()
}

/// What the app is waiting for.
struct Pending {
    assets: Vec<String>,
    pipelines: usize,
    screenshots: usize,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.assets.is_empty() && self.pipelines == 0 && self.screenshots == 0
    }
}

impl core::fmt::Display for Pending {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Assets still loading: {:?}. Pipelines not compiled: {}. Screenshots not taken: {}.",
            self.assets, self.pipelines, self.screenshots
        )
    }
}
