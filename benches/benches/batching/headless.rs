//! An app with Bevy's whole renderer on `wgpu`'s noop backend, which needs no GPU.

use bevy_app::{App, AppLabel, PluginsState, SubApps};
use bevy_asset::AssetPlugin;
use bevy_camera::CameraPlugin;
use bevy_core_pipeline::CorePipelinePlugin;
use bevy_diagnostic::{DiagnosticsPlugin, FrameCountPlugin};
use bevy_ecs::world::World;
use bevy_gizmos::GizmoPlugin;
use bevy_image::ImagePlugin;
use bevy_light::LightPlugin;
use bevy_mesh::MeshPlugin;
use bevy_pbr::PbrPlugin;
use bevy_render::{
    render_resource::{CachedPipelineState, PipelineCache},
    renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue},
    settings::RenderCreation,
    RenderApp, RenderPlugin,
};
use bevy_sprite_render::SpriteRenderPlugin;
use bevy_tasks::{block_on, AsyncComputeTaskPool, ComputeTaskPool, IoTaskPool, TaskPoolBuilder};
use bevy_time::TimePlugin;
use bevy_transform::TransformPlugin;
use bevy_window::{ExitCondition, WindowPlugin};
use core::time::Duration;
use std::time::Instant;
use wgpu::{
    BackendOptions, Backends, DeviceDescriptor, Features, Instance, InstanceDescriptor, Limits,
    NoopBackendOptions, RequestAdapterOptions,
};

/// How long shaders and assets may take to become ready, in a debug build on a slow computer.
const SETUP_TIMEOUT: Duration = Duration::from_secs(300);

/// Creates the app. Nothing is drawn yet: call [`update_until`] after filling the scene.
pub fn headless_app() -> App {
    init_task_pools();

    let mut app = App::new();
    app.add_plugins((
        FrameCountPlugin,
        TimePlugin,
        TransformPlugin,
        DiagnosticsPlugin,
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        },
        AssetPlugin::default(),
        RenderPlugin {
            render_creation: noop_renderer(),
            synchronous_pipeline_compilation: true,
            ..Default::default()
        },
        ImagePlugin::default(),
        MeshPlugin,
        CameraPlugin,
        // `LightPlugin` needs it, if another crate enables that feature.
        GizmoPlugin,
        LightPlugin,
        CorePipelinePlugin,
        SpriteRenderPlugin,
    ));
    app.add_plugins(PbrPlugin {
        // Otherwise it needs the glTF plugin, if another crate enables that feature.
        gltf_enable_standard_materials: false,
        ..Default::default()
    });
    assert_eq!(app.plugins_state(), PluginsState::Ready);
    app.finish();
    app.cleanup();
    app
}

/// Runs frames until every pipeline is ready and `is_done` returns true for the render world.
///
/// Panics if rendering fails or if it takes too long.
pub fn update_until(app: &mut App, is_done: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + SETUP_TIMEOUT;
    loop {
        update_and_assert_renders(app);
        let world = app.sub_app(RenderApp).world();
        if pipelines_are_ready(world.resource::<PipelineCache>()) && is_done(world) {
            break;
        }
        assert!(Instant::now() < deadline, "the scene was never drawn");
        std::thread::yield_now();
    }
    update_and_assert_renders(app);
}

/// Runs one frame, and panics if `wgpu` has reported an error in an earlier one.
///
/// Bevy looks for errors at the start of a frame. From then on it asks the app to exit in each
/// frame, and no longer renders. So this has to follow the frames that it is about.
pub fn update_and_assert_renders(app: &mut App) {
    app.update();
    assert_eq!(app.should_exit(), None, "the renderer has stopped");
}

/// Runs one frame and returns the time that the render world took, extraction included.
pub fn time_render_world(app: &mut App) -> Duration {
    let SubApps { main, sub_apps } = app.sub_apps_mut();
    let render_app = sub_apps
        .get_mut(&RenderApp.intern())
        .expect("the render app was added with `RenderPlugin`");

    main.run_default_schedule();
    let start = Instant::now();
    render_app.extract(main.world_mut());
    render_app.update();
    let elapsed = start.elapsed();
    main.world_mut().clear_trackers();
    elapsed
}

/// Keeps all measured work on one thread, so that the time doesn't depend on how the operating
/// system wakes up others.
///
/// The other two pools need a thread, since assets and, on some platforms, pipelines are loaded
/// there. They have nothing to do once the scene is ready.
fn init_task_pools() {
    ComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(0).build());
    AsyncComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(1).build());
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(1).build());
}

fn noop_renderer() -> RenderCreation {
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::NOOP,
        flags: Default::default(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: BackendOptions {
            noop: NoopBackendOptions {
                enable: true,
                ..Default::default()
            },
            ..Default::default()
        },
    });
    let adapter = block_on(instance.request_adapter(&RequestAdapterOptions::default()))
        .expect("the noop backend should always produce an adapter");
    let (device, queue) = block_on(adapter.request_device(&DeviceDescriptor {
        // Bevy needs these for GPU culling, which it uses on most desktop GPUs.
        required_features: Features::INDIRECT_FIRST_INSTANCE,
        required_limits: Limits {
            max_storage_buffers_per_shader_stage: 16,
            ..Default::default()
        },
        ..Default::default()
    }))
    .expect("the noop backend should always produce a device");

    RenderCreation::manual(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(adapter.get_info()),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
        #[cfg(feature = "raw_vulkan_init")]
        Default::default(),
    )
}

/// Returns false while pipelines wait for shaders. Panics if one can't be created.
fn pipelines_are_ready(cache: &PipelineCache) -> bool {
    if cache.waiting_pipelines().next().is_some() {
        return false;
    }
    for pipeline in cache.pipelines() {
        if let CachedPipelineState::Err(error) = &pipeline.state {
            panic!("a pipeline failed: {error}");
        }
    }
    true
}
