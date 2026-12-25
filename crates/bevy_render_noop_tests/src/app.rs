//! The app that a test drives, one checked frame at a time.

use alloc::collections::BTreeSet;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_asset::{AssetServer, Assets};
use bevy_camera::RenderTarget;
use bevy_ecs::{
    entity::Entity, resource::Resource, schedule::IntoScheduleConfigs, system::ResMut, world::World,
};
use bevy_image::Image;
use bevy_render::{
    render_resource::{PipelineCache, TextureFormat},
    settings::RenderCreation,
    sync_world::RenderEntity,
    Render, RenderApp, RenderSystems,
};

use crate::{
    assets::AssetWatch,
    device::{noop_render_creation, DeviceProfile, WgpuErrors},
    failure::{Problem, RenderFailure},
    frame_log::listen_during,
    passes::{self, EncodedPass, PassWork},
    pipelines::PipelineStates,
    plugins::{add_render_plugins, finish_plugins},
};

/// How long shaders may take to load and compile before a test gives up. It
/// only turns a hang into a failure, so it is far above what a slow computer needs.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(300);

/// How many frames in a row must change nothing before the renderer counts as
/// settled. The first has every pipeline ready when it ends, the second
/// prepares and draws with all of them, and the third takes in what the passes
/// of the second asked for.
const QUIET_FRAMES: usize = 3;

/// The width and height of a render target, in pixels. Nothing is drawn, so
/// the size only has to be valid for every pass.
const TARGET_SIZE: u32 = 64;

/// What each of Bevy's render plugins says, after its name, in the warning
/// with which it gives up on a device.
const NOT_LOADED: &str = " not loaded. ";

/// How often the render schedule has run. A renderer that stopped after an
/// error leaves it unchanged.
#[derive(Resource, Default)]
struct RenderRuns(u64);

fn count_render_run(mut runs: ResMut<RenderRuns>) {
    runs.0 += 1;
}

/// A Bevy app with the whole renderer on `wgpu`'s noop backend.
///
/// Every frame is checked when it ends: see [`RenderTestApp::try_frame`].
pub struct RenderTestApp {
    app: App,
    wgpu_errors: WgpuErrors,
    assets: AssetWatch,
    plugins_not_loaded: Vec<String>,
    last_passes: Vec<EncodedPass>,
}

impl Default for RenderTestApp {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderTestApp {
    /// Creates the app with all built-in render plugins. No frame has run yet.
    pub fn new() -> Self {
        Self::with_setup(|_| {})
    }

    /// Like [`RenderTestApp::new`]. `setup` runs after the built-in plugins are
    /// added and before they are finished: the place for a test's own plugins.
    pub fn with_setup(setup: impl FnOnce(&mut App)) -> Self {
        Self::on_device(&DeviceProfile::default(), setup)
    }

    /// Like [`RenderTestApp::with_setup`], on a device that supports what `profile` says.
    ///
    /// # Panics
    ///
    /// If [`RenderTestApp::try_on_device`] reports a failure.
    pub fn on_device(profile: &DeviceProfile, setup: impl FnOnce(&mut App)) -> Self {
        Self::try_on_device(profile, setup).unwrap_or_else(|failure| panic!("{failure}"))
    }

    /// Like [`RenderTestApp::on_device`], but returns what went wrong while
    /// the plugins were finished: every error that `wgpu` reported or that
    /// was logged. So a fault of a plugin's `finish` is named as that, before
    /// a frame can stumble over what the plugin left behind.
    pub fn try_on_device(
        profile: &DeviceProfile,
        setup: impl FnOnce(&mut App),
    ) -> Result<Self, RenderFailure> {
        Self::try_with_renderer(noop_render_creation(profile), setup)
    }

    /// Like [`RenderTestApp::try_on_device`], with the device that
    /// `renderer` names. For the few tests that need a real device: see
    /// [`software_render_creation`](crate::software_render_creation).
    pub fn try_with_renderer(
        renderer: RenderCreation,
        setup: impl FnOnce(&mut App),
    ) -> Result<Self, RenderFailure> {
        let wgpu_errors = WgpuErrors::default();
        let mut app = App::new();
        add_render_plugins(&mut app, renderer, &wgpu_errors);
        app.sub_app_mut(RenderApp)
            .init_resource::<RenderRuns>()
            .add_systems(Render, count_render_run.in_set(RenderSystems::Cleanup));
        setup(&mut app);
        let heard = listen_during(|| finish_plugins(&mut app));
        let mut plugins_not_loaded = heard.warnings;
        plugins_not_loaded.retain(|warning| warning.contains(NOT_LOADED));

        let mut problems: Vec<Problem> = Vec::new();
        problems.extend(wgpu_errors.take().into_iter().map(Problem::Wgpu));
        problems.extend(heard.errors.into_iter().map(Problem::ErrorLogged));
        RenderFailure::check(problems)?;
        let assets = AssetWatch::new(app.world());
        Ok(Self {
            app,
            wgpu_errors,
            assets,
            plugins_not_loaded,
            last_passes: Vec::new(),
        })
    }

    /// The warnings of the plugins that gave up when they were finished,
    /// because the device lacks what they need, in the order of the plugins.
    /// Each starts with the plugin's name.
    ///
    /// Such a plugin adds no systems, so its passes and shaders aren't
    /// tested, and nothing else says so.
    pub fn plugins_not_loaded(&self) -> &[String] {
        &self.plugins_not_loaded
    }

    /// The world that the game's entities are in.
    pub fn main_world(&self) -> &World {
        self.app.world()
    }

    /// The world that the game's entities are in.
    pub fn main_world_mut(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// The world that the renderer works in.
    pub fn render_world(&self) -> &World {
        self.app.sub_app(RenderApp).world()
    }

    /// The world that the renderer works in.
    pub fn render_world_mut(&mut self) -> &mut World {
        self.app.sub_app_mut(RenderApp).world_mut()
    }

    /// Runs one frame and reports everything that went wrong in it.
    ///
    /// A frame fails if `wgpu` reported an error during it, if an error was
    /// logged, as Bevy does when a draw function fails, if a pipeline can't be
    /// created, if the asset server has announced that an asset didn't load,
    /// if the app asked to exit, or if the render schedule didn't run.
    ///
    /// A frame that drew nothing doesn't fail by that: a scene says what it
    /// should draw with [`RenderTestApp::assert_passes`].
    pub fn try_frame(&mut self) -> Result<(), RenderFailure> {
        let runs_before = self.render_runs();
        let heard = listen_during(|| self.app.update());
        self.last_passes = heard.passes;

        let mut problems: Vec<Problem> = Vec::new();
        problems.extend(heard.errors.into_iter().map(Problem::ErrorLogged));
        if let Some(exit) = self.app.should_exit() {
            problems.push(Problem::Exit(format!("{exit:?}")));
        }
        if self.render_runs() != runs_before + 1 {
            problems.push(Problem::NotRendered);
        }
        problems.extend(self.wgpu_errors.take().into_iter().map(Problem::Wgpu));
        problems.extend(self.pipeline_states().failed);
        problems.extend(self.assets.failed(self.app.world()));
        RenderFailure::check(problems)
    }

    /// Runs one frame.
    ///
    /// # Panics
    ///
    /// If [`RenderTestApp::try_frame`] reports a failure.
    pub fn frame(&mut self) {
        self.try_frame()
            .unwrap_or_else(|failure| panic!("{failure}"));
    }

    /// Runs frames until the renderer has nothing left to prepare: every
    /// built-in asset that was asked for is loaded, every pipeline is created,
    /// and a few more frames asked for nothing new.
    ///
    /// Fails like [`RenderTestApp::try_frame`], and if that state isn't reached in time.
    pub fn try_settle(&mut self) -> Result<(), RenderFailure> {
        self.try_settle_within(SETTLE_TIMEOUT)
    }

    /// Like [`RenderTestApp::try_settle`], but gives up after `patience`. For a
    /// test of something that never gets ready.
    ///
    /// The frame that makes the renderer settled counts even if it ends
    /// after `patience` has run out.
    pub fn try_settle_within(&mut self, patience: Duration) -> Result<(), RenderFailure> {
        let deadline = Instant::now() + patience;
        let mut quiet_frames = 0;
        let mut pipelines_before = None;
        // Ends when the renderer is settled, when a frame fails, or with the
        // first frame that ends after the deadline.
        loop {
            self.try_frame()?;
            let pipelines = self.pipeline_states();
            let waiting = self.waiting_for(&pipelines);
            let is_quiet = waiting.is_empty() && pipelines_before == Some(pipelines.count);
            quiet_frames = if is_quiet { quiet_frames + 1 } else { 0 };
            if quiet_frames >= QUIET_FRAMES {
                return Ok(());
            }
            if Instant::now() > deadline {
                let unsettled = if waiting.is_empty() {
                    Problem::NotQuiet {
                        pipelines_before,
                        pipelines: pipelines.count,
                        quiet_frames,
                    }
                } else {
                    Problem::StillWaiting(waiting)
                };
                return Err(RenderFailure(vec![unsettled]));
            }
            pipelines_before = Some(pipelines.count);
        }
    }

    /// Runs frames until the renderer has nothing left to prepare.
    ///
    /// # Panics
    ///
    /// If [`RenderTestApp::try_settle`] reports a failure.
    pub fn settle(&mut self) {
        self.try_settle()
            .unwrap_or_else(|failure| panic!("{failure}"));
    }

    /// The passes that `wgpu` encoded in the last frame, with the draws of each.
    pub fn passes(&self) -> &[EncodedPass] {
        &self.last_passes
    }

    /// Compares the passes of the last frame with the work that a scene
    /// should cause, and returns a line for each label that differs: one that
    /// is missing, one that isn't expected, and one with other numbers.
    pub fn pass_complaints(&self, expected: &[PassWork<'_>]) -> Vec<String> {
        passes::complaints(&self.last_passes, expected)
    }

    /// Checks that the last frame did the work that a scene should cause.
    ///
    /// A pass that Bevy skips is silent: its system returns when a view has
    /// lost a component that the pass asks for, and a draw function may skip
    /// its item. So a scene lists every pass with its draws.
    ///
    /// # Panics
    ///
    /// If [`RenderTestApp::pass_complaints`] returns a line. The message
    /// holds the list as it would have to be.
    #[track_caller]
    pub fn assert_passes(&self, expected: &[PassWork<'_>]) {
        let complaints = self.pass_complaints(expected);
        assert!(
            complaints.is_empty(),
            "the last frame didn't do the work of the scene:\n{}\n\nIf Bevy's passes changed \
            on purpose, for example by a merge from upstream, this is the scene's new list:\n{}",
            complaints.join("\n"),
            passes::table(&self.last_passes)
        );
    }

    /// The labels of the pipelines that are created and usable, sorted. A label
    /// appears once for each variant of its pipeline.
    pub fn ready_pipelines(&self) -> Vec<String> {
        let mut labels = self.pipeline_states().ready;
        labels.sort();
        labels
    }

    /// Makes a small texture for a camera to draw to, since there is no window.
    pub fn render_target(&mut self) -> RenderTarget {
        let size = TARGET_SIZE;
        let image = Image::new_target_texture(size, size, TextureFormat::Rgba8UnormSrgb, None);
        let mut images = self.main_world_mut().resource_mut::<Assets<Image>>();
        RenderTarget::Image(images.add(image).into())
    }

    /// The short names of the components that the render world holds for an
    /// entity of the main world. Empty if the render world doesn't know it.
    pub fn render_components(&self, main_entity: Entity) -> BTreeSet<String> {
        let Some(render_entity) = self.main_world().get::<RenderEntity>(main_entity) else {
            return BTreeSet::new();
        };
        let Ok(components) = self.render_world().inspect_entity(render_entity.id()) else {
            return BTreeSet::new();
        };
        components
            .map(|(_, component)| component.name().shortname().to_string())
            .collect()
    }

    fn waiting_for(&self, pipelines: &PipelineStates) -> Vec<String> {
        let mut waiting = self.assets.loading(self.asset_server());
        waiting.extend(pipelines.waiting.iter().cloned());
        waiting
    }

    fn pipeline_states(&self) -> PipelineStates {
        PipelineStates::of(self.render_world().resource::<PipelineCache>())
    }

    fn asset_server(&self) -> &AssetServer {
        self.main_world().resource::<AssetServer>()
    }

    fn render_runs(&self) -> u64 {
        self.render_world().resource::<RenderRuns>().0
    }
}
