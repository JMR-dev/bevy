//! The plugins of a rendering app, without a window and without a GPU.

use bevy_app::{App, Plugin, PluginsState};
use bevy_asset::AssetPlugin;
use bevy_diagnostic::{DiagnosticsPlugin, FrameCountPlugin};
use bevy_input::InputPlugin;
use bevy_pbr::PbrPlugin;
use bevy_render::{renderer::RenderDevice, RenderPlugin};
use bevy_tasks::{AsyncComputeTaskPool, ComputeTaskPool, IoTaskPool, TaskPoolBuilder};
use bevy_time::TimePlugin;
use bevy_transform::TransformPlugin;
use bevy_window::{ExitCondition, WindowPlugin};

use crate::device::{noop_render_creation, DeviceProfile, WgpuErrors};

/// Makes the harness take the device's errors from the moment on at which
/// other plugins can use the device.
///
/// The render plugin hands the device to the app, and installs Bevy's error
/// handler, when it is finished. Plugins are finished in the order in which
/// they were added, so this one, added right after the render plugin, comes
/// before every plugin that creates something on the device.
struct WatchWgpuErrors(WgpuErrors);

impl Plugin for WatchWgpuErrors {
    fn build(&self, _: &mut App) {}

    fn finish(&self, app: &mut App) {
        self.0.watch(app.world().resource::<RenderDevice>());
    }
}

/// Adds every built-in plugin that renders, in the order of Bevy's
/// `DefaultPlugins`, and then the ones with passes of their own that an app
/// adds by itself: auto exposure, and the wireframes of 3D and of 2D meshes.
///
/// Left out: the plugins that open a window, sound, gamepads, glTF, scenes,
/// animation and states. Pipelines are compiled when they are first asked
/// for, not on another thread.
///
/// Three kinds of passes are left out too, so no test sees them:
///
/// - those of meshlets, behind the `meshlet` feature of `bevy_pbr`,
/// - those of Solari, the ray tracing renderer in `bevy_solari`,
/// - those of DLSS, which need a library that isn't part of Bevy.
///
/// What `wgpu` reports from the first plugin's `finish` on goes to `wgpu_errors`.
pub(crate) fn add_render_plugins(app: &mut App, profile: &DeviceProfile, wgpu_errors: &WgpuErrors) {
    init_task_pools();
    app.add_plugins((
        FrameCountPlugin,
        TimePlugin,
        TransformPlugin,
        DiagnosticsPlugin,
        InputPlugin,
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        },
        AssetPlugin::default(),
        RenderPlugin {
            render_creation: noop_render_creation(profile),
            synchronous_pipeline_compilation: true,
            ..Default::default()
        },
        WatchWgpuErrors(wgpu_errors.clone()),
        bevy_image::ImagePlugin::default(),
        bevy_mesh::MeshPlugin,
        bevy_camera::CameraPlugin,
        bevy_light::LightPlugin,
    ));
    app.add_plugins((
        bevy_core_pipeline::CorePipelinePlugin,
        bevy_post_process::PostProcessPlugin,
        bevy_anti_alias::AntiAliasPlugin,
        bevy_sprite::SpritePlugin,
        bevy_sprite_render::SpriteRenderPlugin,
        bevy_text::TextPlugin,
        bevy_ui::UiPlugin,
        bevy_ui_render::UiRenderPlugin,
        PbrPlugin {
            // With it, the plugin needs the glTF plugin whenever another crate
            // of the build turns `bevy_pbr`'s glTF support on.
            gltf_enable_standard_materials: false,
            ..Default::default()
        },
        bevy_gizmos::GizmoPlugin,
        bevy_gizmos_render::GizmoRenderPlugin,
        // The UI plugin asks for its resources once UI picking is compiled
        // in, as it is in Bevy's default profile.
        bevy_picking::DefaultPickingPlugins,
    ));
    app.add_plugins((
        bevy_post_process::auto_exposure::AutoExposurePlugin,
        bevy_pbr::wireframe::WireframePlugin::default(),
        bevy_sprite_render::Wireframe2dPlugin::default(),
    ));
}

/// Does what an app's runner does before the first frame.
///
/// # Panics
///
/// If a plugin still waits for something, which none does with a device made by hand.
pub(crate) fn finish_plugins(app: &mut App) {
    assert_eq!(
        app.plugins_state(),
        PluginsState::Ready,
        "a plugin isn't ready, though the device already exists"
    );
    app.finish();
    app.cleanup();
}

/// Gives the task pools a fixed size, so that a test behaves the same on any computer.
///
/// The pool for systems has no thread of its own, so systems run on a thread
/// that drives a frame. That isn't always the frame's own thread: the pools
/// belong to the process, and the apps of tests that run side by side share
/// this pool's queue, so a thread that drives one app also runs systems of
/// another. Only because `frame_log.rs` lets one app work at a time do all
/// systems of a frame run on the thread that drives it.
///
/// Assets load on one other thread, and nothing uses the third pool while
/// pipelines are compiled in place. If another test made the pools first,
/// they stay as that test made them.
fn init_task_pools() {
    ComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(0).build());
    AsyncComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(1).build());
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(1).build());
}
