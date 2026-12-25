#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Experimental native Vulkan renderer backend for Bevy, built on [`ash`].
//!
//! This crate is a spike: it renders a clear and a triangle into each window,
//! beside (not instead of) the wgpu-based `bevy_render`. Do not add both
//! `RenderPlugin` and [`VulkanPlugin`] to the same app.
//!
//! Don't load shaders from anyone you don't trust: a WGSL file of a few lines,
//! or a small SPIR-V file, can use up all memory. See
//! [`shader_translation::wgsl_to_spirv`] and
//! [`shader_translation::translate_spirv`].

extern crate alloc;

pub mod adapter;
pub mod binding_check;
#[cfg(test)]
mod binding_check_tests;
#[expect(unsafe_code, reason = "records and submits the triangle's frame")]
pub mod commands;
mod constant_values;
#[cfg(test)]
mod constant_values_tests;
mod device_loss;
pub mod entry_point;
pub mod extract;
#[cfg(test)]
#[expect(unsafe_code, reason = "makes window handles without a window")]
mod extract_tests;
pub mod interface_check;
#[cfg(test)]
mod interface_check_tests;
pub mod open_device;
#[expect(unsafe_code, reason = "creates and destroys the triangle's pipeline")]
mod pipeline;
#[expect(
    unsafe_code,
    reason = "vouches for the shaders pipelines are built from"
)]
pub mod pipeline_builder;
#[cfg(test)]
#[expect(unsafe_code, reason = "dispatches a pipeline and reads its output")]
mod pipeline_builder_tests;
#[expect(unsafe_code, reason = "presents with IDs and paces frames")]
pub mod present_timing;
#[expect(unsafe_code, reason = "acquires, records and presents a frame")]
pub mod render;
pub mod resources;
#[expect(unsafe_code, reason = "vouches for the SPIR-V naga wrote")]
pub mod shader;
#[cfg(test)]
mod shader_feature_tests;
pub mod shader_interface;
mod shader_limits;
#[cfg(test)]
mod shader_limits_tests;
mod shader_nesting;
pub mod shader_translation;
mod short_numbers;
#[cfg(test)]
mod smoke_test;
mod spirv_lists;
#[cfg(test)]
mod spirv_lists_tests;
mod surface_loss;
#[cfg(test)]
mod test_support;
pub mod timing;
mod type_sizes;
#[expect(unsafe_code, reason = "creates a surface from a window's raw handles")]
pub mod window;
mod workgroup_memory;

pub use bevy_vulkan_rhi as rhi;

use alloc::sync::Arc;

use bevy_app::{App, AppLabel, Plugin};
use bevy_asset::{embedded_asset, load_embedded_asset, AssetApp, Assets, Handle};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{ScheduleLabel, SystemSet};
use bevy_ecs::system::RunSystemOnce;
use bevy_extract::{ExtractPlugin, ExtractSchedule, SyncToSubWorld};
use bevy_log::{error, info, warn};
use bevy_shader::{load_shader_library, Shader, ShaderLoader};
use bevy_window::{DisplayHandleResource, Window};
use raw_window_handle::HasDisplayHandle;

use crate::render::{FrameTimer, TriangleShaderId};
use crate::resources::VulkanInstance;
use crate::window::RequestedPresentMode;
use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};
use bevy_vulkan_rhi::surface_config::{parse_present_mode, PRESENT_MODE_ENV};
use bevy_vulkan_rhi::validation::{ValidationExtras, ValidationLog, VALIDATION_EXTRA_ENV};

/// Label for the Vulkan rendering sub-app.
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, AppLabel, Default)]
pub struct VulkanApp;

/// The schedule the Vulkan sub-app runs every frame, after extraction.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct VulkanRender;

/// Ordered phases of [`VulkanRender`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum VulkanSystems {
    /// Applies commands queued during extraction.
    ExtractCommands,
    /// Creates devices, surfaces, swapchains and pipelines.
    Prepare,
    /// Records, submits and presents frames.
    Render,
    /// Despawns temporary entities.
    Cleanup,
}

impl VulkanRender {
    /// Builds the schedule with its phases chained in order.
    pub fn base_schedule() -> Schedule {
        let mut schedule = Schedule::new(Self);
        schedule.configure_sets(
            (
                VulkanSystems::ExtractCommands,
                VulkanSystems::Prepare,
                VulkanSystems::Render,
                VulkanSystems::Cleanup,
            )
                .chain(),
        );
        schedule
    }
}

/// Adds the Vulkan sub-app. Add it after `WinitPlugin`, so the display handle exists.
#[derive(Default)]
pub struct VulkanPlugin {
    /// Receives the instance's validation errors; clone it before adding the plugin
    /// to read the count after the app exits.
    pub validation_log: Arc<ValidationLog>,
}

/// Keeps the triangle shader loaded in the main world.
#[derive(Resource)]
struct TriangleShader(
    #[expect(dead_code, reason = "held only to keep the asset loaded")] Handle<Shader>,
);

impl Plugin for VulkanPlugin {
    fn build(&self, app: &mut App) {
        // `bevy_render` registers these in `RenderPlugin`; this backend can't rely on it.
        if !app.world().contains_resource::<Assets<Shader>>() {
            app.init_asset::<Shader>()
                .init_asset_loader::<ShaderLoader>();
        }
        load_shader_library!(app, "triangle_colors.wesl");
        embedded_asset!(app, "triangle.wesl");
        let shader: Handle<Shader> = load_embedded_asset!(app, "triangle.wesl");
        let shader_id = shader.id();
        app.insert_resource(TriangleShader(shader));

        app.add_plugins(ExtractPlugin::<VulkanApp>::new(
            |_main_world, _sub_world| {},
            VulkanRender::base_schedule,
            VulkanRender.intern(),
            VulkanSystems::ExtractCommands.intern(),
            VulkanSystems::Cleanup.intern(),
        ));
        sync_windows_to_sub_app(app);

        let sub_app = app.sub_app_mut(VulkanApp);
        // `ExtractPlugin` leaves the update schedule unset.
        sub_app.update_schedule = Some(VulkanRender.intern());
        sub_app
            .insert_resource(TriangleShaderId(shader_id))
            .insert_resource(requested_present_mode())
            .insert_resource(present_timing::PresentTimingRequested::from_env())
            .init_resource::<FrameTimer>()
            .add_systems(
                ExtractSchedule,
                (
                    (extract::drop_old_handles, extract::extract_windows).chain(),
                    extract::extract_shaders,
                ),
            )
            .add_systems(
                VulkanRender,
                (
                    render::start_frame_timer.in_set(VulkanSystems::ExtractCommands),
                    (
                        surface_loss::drop_lost_surfaces,
                        window::create_window_states.run_if(device_loss::device_usable),
                        window::prepare_swapchains,
                        render::prepare_pipelines,
                    )
                        .chain()
                        .in_set(VulkanSystems::Prepare),
                    render::render_windows.in_set(VulkanSystems::Render),
                    (device_loss::report_device_loss, render::finish_frame_timer)
                        .in_set(VulkanSystems::Cleanup),
                ),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(display) = app.world().get_resource::<DisplayHandleResource>() else {
            info!("No display handle; the Vulkan backend stays idle");
            return;
        };
        let display = match display.display_handle() {
            Ok(handle) => handle.as_raw(),
            Err(error) => {
                error!("Display handle unavailable; the Vulkan backend stays idle: {error}");
                return;
            }
        };
        let options = InstanceOptions {
            display: Some(display),
            validation_log: self.validation_log.clone(),
            validation_extras: validation_extras_from_env(),
            extensions: Vec::new(),
        };
        match InstanceShared::new(options) {
            Ok(instance) => {
                app.sub_app_mut(VulkanApp)
                    .insert_resource(VulkanInstance(instance));
            }
            Err(error) => error!("Vulkan instance creation failed: {error}"),
        }
    }
}

/// Reads [`VALIDATION_EXTRA_ENV`]; an unknown name turns no extras on.
fn validation_extras_from_env() -> ValidationExtras {
    let value = std::env::var(VALIDATION_EXTRA_ENV).unwrap_or_default();
    ValidationExtras::parse(&value).unwrap_or_else(|error| {
        warn!("Ignoring {VALIDATION_EXTRA_ENV}: {error}");
        ValidationExtras::default()
    })
}

/// Marks windows for syncing into the sub-app, as `bevy_render` does for its own.
fn sync_windows_to_sub_app(app: &mut App) {
    app.add_observer(|add: On<Add<Window>>, mut commands: Commands| {
        commands
            .entity(add.entity)
            .insert(SyncToSubWorld::<VulkanApp>::default());
    });
    // Windows spawned before this plugin was added never trigger the observer.
    let result = app.world_mut().run_system_once(
        |mut commands: Commands, windows: Query<Entity, With<Window>>| {
            for entity in &windows {
                commands
                    .entity(entity)
                    .insert(SyncToSubWorld::<VulkanApp>::default());
            }
        },
    );
    if let Err(error) = result {
        error!("Could not mark existing windows for Vulkan rendering: {error}");
    }
}

fn requested_present_mode() -> RequestedPresentMode {
    let Ok(name) = std::env::var(PRESENT_MODE_ENV) else {
        return RequestedPresentMode(None);
    };
    let mode = parse_present_mode(&name);
    if mode.is_none() {
        warn!("Ignoring unknown {PRESENT_MODE_ENV} value {name:?}; using FIFO");
    }
    RequestedPresentMode(mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::TaskPoolPlugin;
    use bevy_asset::AssetPlugin;

    #[derive(Resource, Default)]
    struct RenderRuns(u32);

    fn count_render_run(mut runs: ResMut<RenderRuns>) {
        runs.0 += 1;
    }

    fn headless_app() -> App {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));
        app
    }

    #[test]
    fn registers_shader_assets() {
        let mut app = headless_app();
        app.add_plugins(VulkanPlugin::default());
        app.finish();
        assert!(app.world().contains_resource::<Assets<Shader>>());
    }

    #[test]
    fn tolerates_shader_assets_registered_elsewhere() {
        let mut app = headless_app();
        app.init_asset::<Shader>()
            .init_asset_loader::<ShaderLoader>();
        app.add_plugins(VulkanPlugin::default());
        app.finish();
        app.update();
        assert!(app.world().contains_resource::<Assets<Shader>>());
    }

    #[test]
    fn runs_the_render_schedule_each_update() {
        let mut app = headless_app();
        app.add_plugins(VulkanPlugin::default());
        let sub_app = app.sub_app_mut(VulkanApp);
        sub_app.init_resource::<RenderRuns>();
        sub_app.add_systems(VulkanRender, count_render_run.in_set(VulkanSystems::Render));
        app.finish();
        app.update();
        app.update();
        let runs = app.sub_app(VulkanApp).world().resource::<RenderRuns>();
        assert_eq!(runs.0, 2);
    }

    #[test]
    fn creates_no_vulkan_instance_without_a_display() {
        let mut app = headless_app();
        app.add_plugins(VulkanPlugin::default());
        app.finish();
        app.update();
        let sub_world = app.sub_app(VulkanApp).world();
        assert!(!sub_world.contains_resource::<VulkanInstance>());
    }
}
