//! Pipeline preparation, the per-frame render system, and frame timing.

use alloc::sync::Arc;
use std::time::Instant;

use bevy_asset::AssetId;
use bevy_ecs::prelude::*;
use bevy_log::{debug, error, info};
use bevy_shader::{Shader, ShaderCacheError};

use crate::commands::{record_frame, submit_frame, FrameTarget};
use crate::pipeline::TrianglePipeline;
use crate::pipeline_builder::BuildError;
use crate::shader::VulkanShaderCache;
use crate::surface_loss::is_surface_lost;
use crate::timing::FrameTimeStats;
use crate::window::VulkanWindowState;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::pipeline::PipelineError;
use bevy_vulkan_rhi::swapchain::Acquire;

/// The `ShaderCache` pipeline id used for the triangle.
const TRIANGLE_PIPELINE_ID: usize = 0;

/// The triangle shader's asset id, copied into the sub-app.
#[derive(Resource, Clone, Copy)]
pub struct TriangleShaderId(pub AssetId<Shader>);

/// Measures the CPU time of the render schedule.
#[derive(Resource, Default)]
pub struct FrameTimer {
    started: Option<Instant>,
    stats: FrameTimeStats,
}

/// Starts the frame timer. Runs first in the render schedule.
pub fn start_frame_timer(mut timer: ResMut<FrameTimer>) {
    timer.started = Some(Instant::now());
}

/// Stops the frame timer and logs a summary after each batch.
pub fn finish_frame_timer(mut timer: ResMut<FrameTimer>) {
    let Some(started) = timer.started.take() else {
        return;
    };
    if let Some(summary) = timer.stats.record(started.elapsed()) {
        info!(
            "Vulkan render schedule CPU time over {} frames: median {:?}, p95 {:?}",
            summary.frames, summary.median, summary.p95
        );
    }
}

/// Builds the triangle pipeline once the swapchain format and the shader are available.
pub fn prepare_pipelines(
    shader_cache: Option<ResMut<VulkanShaderCache>>,
    shader: Res<TriangleShaderId>,
    mut windows: Query<&mut VulkanWindowState>,
    mut logged_error: Local<bool>,
) {
    for mut state in &mut windows {
        drop_misfit_pipeline(&mut state);
    }
    let Some(mut shader_cache) = shader_cache else {
        return;
    };
    if core::mem::take(&mut shader_cache.pipelines_dirty) {
        for mut state in &mut windows {
            state.pipeline_stale = true;
        }
    }
    for mut state in &mut windows {
        if state.device.is_lost() {
            continue;
        }
        let Some(format) = format_to_build_for(&state) else {
            continue;
        };
        let built = build_pipeline(&state.device, &mut shader_cache, shader.0, format);
        state.pipeline_stale = still_stale(&built);
        state.refused_for = (built.is_err() && !state.pipeline_stale).then_some(format);
        match built {
            Ok(pipeline) => {
                state.pipeline = Some(pipeline);
                *logged_error = false;
            }
            Err(BuildError::Shader(error)) if still_loading(&error) => {}
            Err(error) if !*logged_error => {
                error!("Triangle pipeline failed: {error}");
                *logged_error = true;
            }
            Err(_) => {}
        }
    }
}

/// Drops a pipeline that can't draw to the swapchain's images, since they
/// have another format. Without a new one, the window skips its frames.
fn drop_misfit_pipeline(state: &mut VulkanWindowState) {
    if let (Some(pipeline), Some(swapchain)) = (&state.pipeline, &state.swapchain)
        && pipeline.color_format() != swapchain.format().format
    {
        state.pipeline = None;
    }
}

/// The format a window needs a new pipeline for, if it needs one and
/// building it could work.
fn format_to_build_for(state: &VulkanWindowState) -> Option<ash::vk::Format> {
    let format = Some(state.swapchain.as_ref()?.format().format);
    let built_for = state.pipeline.as_ref().map(TrianglePipeline::color_format);
    let settled = built_for == format || state.refused_for == format;
    if settled && !state.pipeline_stale {
        return None;
    }
    format
}

/// Whether a window's pipeline still has an old shader after an attempt to
/// build a new one gave `built`, so the next frame should try again. A
/// shader that doesn't compile or fit waits for its next change instead.
fn still_stale<T>(built: &Result<T, BuildError>) -> bool {
    match built {
        Err(BuildError::Shader(error)) => still_loading(error),
        Err(BuildError::Vulkan(_)) => true,
        Ok(_) | Err(_) => false,
    }
}

fn still_loading(error: &ShaderCacheError) -> bool {
    matches!(
        error,
        ShaderCacheError::ShaderNotLoaded(_)
            | ShaderCacheError::ShaderImportNotYetAvailable
            | ShaderCacheError::CompilerUnavailable(_)
    )
}

/// Builds the triangle pipeline for a window on `device`. Refuses a cache
/// that compiles for another device, since an app can replace the cache.
fn build_pipeline(
    device: &Arc<DeviceShared>,
    shader_cache: &mut VulkanShaderCache,
    shader: AssetId<Shader>,
    format: ash::vk::Format,
) -> Result<TrianglePipeline, BuildError> {
    let shader = shader_cache.cache.get(TRIANGLE_PIPELINE_ID, shader, &[])?;
    if !Arc::ptr_eq(device, shader.module().device()) {
        let refusal = PipelineError::Invalid("the shader module is from another device");
        return Err(VulkanError::from(refusal).into());
    }
    TrianglePipeline::new(&shader, format)
}

/// Acquires, records, submits and presents one frame per ready window.
/// Skips windows whose device was lost.
pub fn render_windows(mut windows: Query<(Entity, &mut VulkanWindowState)>) {
    for (entity, mut state) in &mut windows {
        if state.device.is_lost() {
            continue;
        }
        if let Err(error) = render_window(&mut state) {
            if state.device.is_lost() {
                // `report_device_loss` logs it, once for all its windows.
                continue;
            }
            // The rebuild replaces an image acquired but never presented, and
            // `FrameSync::begin` the semaphore its acquire signaled.
            error!("Rendering window {entity} failed: {error}");
            state.rebuild_reason = Some("render error");
            state.surface_lost = is_surface_lost(&error);
        }
    }
}

fn render_window(state: &mut VulkanWindowState) -> Result<(), VulkanError> {
    let VulkanWindowState {
        device,
        pipeline: Some(pipeline),
        swapchain: Some(swapchain),
        frames,
        timing,
        ..
    } = state
    else {
        return Ok(());
    };
    // SAFETY: below, each frame is marked as soon as it is submitted, and its
    // submission waits on the slot's semaphore and signals the timeline.
    let Some(ticket) = unsafe { frames.begin() }? else {
        return Ok(());
    };
    let present_id = match timing {
        Some(timing) => Some(timing.begin_frame(swapchain)?),
        None => None,
    };
    let slot = frames.slot(&ticket);
    // SAFETY: `begin` waited for the slot's last frame, whose submission waited
    // on this semaphore, and replaces it when a frame wasn't submitted.
    let (image, suboptimal) = match unsafe { swapchain.acquire(slot.image_available) }? {
        Acquire::Ready { image, suboptimal } => (image, suboptimal),
        Acquire::NotReady => {
            debug!("Swapchain image not ready within the timeout; skipping a frame");
            return Ok(());
        }
        Acquire::OutOfDate => {
            state.rebuild_reason = Some("acquire: out of date");
            return Ok(());
        }
    };
    let target = FrameTarget {
        image: &image,
        extent: swapchain.extent(),
        pipeline: pipeline.raw(),
    };
    record_frame(device.raw(), slot, &target)?;
    let timed = timing.as_ref().zip(present_id);
    if let Some((timing, id)) = timed {
        timing.mark(swapchain, id, ash::vk::LatencyMarkerNV::RENDERSUBMIT_START)?;
    }
    submit_frame(device, slot, &ticket, frames.timeline(), &image)?;
    frames.mark_submitted(&ticket);
    let present_wants_rebuild = match timed {
        Some((timing, id)) => {
            timing.mark(swapchain, id, ash::vk::LatencyMarkerNV::RENDERSUBMIT_END)?;
            // SAFETY: the frame just submitted signals the image's semaphore
            // and leaves the image ready to present.
            unsafe { timing.present(swapchain, &image, id) }?
        }
        // SAFETY: as above.
        None => unsafe { swapchain.present(&image) }?,
    };
    state.has_presented = true;
    if suboptimal {
        state.rebuild_reason = Some("acquire: suboptimal");
    } else if present_wants_rebuild {
        state.rebuild_reason = Some("present: suboptimal or out of date");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry_point::EntryPointError;
    use crate::present_timing::PresentTiming;
    use crate::resources::VulkanDevice;
    use crate::test_support::headless_surface;
    use crate::{VulkanApp, VulkanPlugin};
    use bevy_app::{App, TaskPoolPlugin};
    use bevy_asset::AssetPlugin;
    use bevy_ecs::system::RunSystemOnce;
    use bevy_vulkan_rhi::device_request::DeviceRequest;
    use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};
    use bevy_vulkan_rhi::swapchain::Swapchain;

    const FORMAT: ash::vk::Format = ash::vk::Format::B8G8R8A8_SRGB;
    const VERTEX: &str = "@vertex fn vertex() -> @builtin(position) vec4<f32> {
            return vec4<f32>();
        }";
    const FRAGMENT: &str = "@fragment fn fragment() -> @location(0) vec4<f32> {
            return vec4<f32>();
        }";

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn windows_refuse_a_shader_cache_for_another_device() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let open =
            || DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        let (ours, theirs) = (open(), open());
        let mut cache = VulkanShaderCache::new(&theirs);
        let id = AssetId::default();
        let source = format!("{VERTEX} {FRAGMENT}");
        cache.set_shader(id, Shader::from_wgsl(source, "triangle.wgsl"));
        assert!(build_pipeline(&theirs, &mut cache, id, FORMAT).is_ok());
        let refused = build_pipeline(&ours, &mut cache, id, FORMAT);
        assert!(matches!(refused, Err(BuildError::Vulkan(_))));
    }

    /// A headless window on a device of its own, with a swapchain and no
    /// pipeline, and a cache with a shader for one. `None` after a skip line.
    fn headless_window(
        test_name: &str,
        instance: &Arc<InstanceShared>,
    ) -> Option<(VulkanWindowState, VulkanShaderCache)> {
        let surface = headless_surface(test_name, instance)?;
        let device =
            DeviceShared::new(instance, &DeviceRequest::default(), Some(&surface)).expect("device");
        let swapchain = Swapchain::new(&device, &surface, (64, 64), None, None)
            .expect("swapchain")
            .expect("the surface has area");
        let mut cache = VulkanShaderCache::new(&device);
        let source = format!("{VERTEX} {FRAGMENT}");
        cache.set_shader(
            AssetId::default(),
            Shader::from_wgsl(source, "triangle.wgsl"),
        );
        let mut state = VulkanWindowState::new(device, surface).expect("window state");
        state.swapchain = Some(swapchain);
        state.rebuild_reason = None;
        Some((state, cache))
    }

    fn swapchain_format(state: &VulkanWindowState) -> ash::vk::Format {
        state.swapchain.as_ref().unwrap().format().format
    }

    /// A headless window that is ready to draw.
    fn ready_window(test_name: &str, instance: &Arc<InstanceShared>) -> Option<VulkanWindowState> {
        let (mut state, mut cache) = headless_window(test_name, instance)?;
        let format = swapchain_format(&state);
        let pipeline = build_pipeline(&state.device, &mut cache, AssetId::default(), format);
        state.pipeline = Some(pipeline.expect("pipeline"));
        Some(state)
    }

    /// How many frames `window` has submitted.
    fn frames_drawn(world: &mut World, window: Entity) -> u64 {
        let mut state = world.get_mut::<VulkanWindowState>(window).unwrap();
        // SAFETY: only `render_window` submits, and it marks its frames.
        let next = unsafe { state.frames.begin() }.unwrap().unwrap();
        next.signal_value() - 1
    }

    /// The first window's timing is from the second's device, so its frames
    /// fail as they would on a device that is lost.
    #[test]
    #[ignore = "requires a Vulkan 1.3 device that presents headless"]
    fn a_lost_device_stops_only_its_own_windows() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let log = instance.validation_log().clone();
        let test_name = "a_lost_device_stops_only_its_own_windows";
        let Some(mut failing) = ready_window(test_name, &instance) else {
            return;
        };
        let healthy = ready_window(test_name, &instance).expect("a second window");
        failing.timing = Some(PresentTiming::with_semaphore(healthy.device.clone(), None));
        let lost = failing.device.clone();
        lost.note_error(VulkanError::Call {
            call: "vkQueueSubmit2",
            result: ash::vk::Result::ERROR_DEVICE_LOST,
        });

        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            VulkanPlugin::default(),
        ));
        app.finish();
        let world = app.sub_app_mut(VulkanApp).world_mut();
        world.insert_resource(VulkanDevice(lost));
        let failing = world.spawn(failing).id();
        let healthy = world.spawn(healthy).id();
        for _ in 0..3 {
            app.update();
        }
        let world = app.sub_app_mut(VulkanApp).world_mut();
        assert_eq!(frames_drawn(world, failing), 0);
        assert_eq!(frames_drawn(world, healthy), 3);
        for (window, presented) in [(failing, false), (healthy, true)] {
            let state = world.get::<VulkanWindowState>(window).unwrap();
            assert_eq!(state.has_presented, presented);
        }

        drop((app, instance));
        assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    }

    /// Whether a window's pipeline, made for the format `built_for` picks
    /// given the swapchain's, is still there after a rebuild that fails, for
    /// want of the shader or of the whole cache. `None` after a skip line.
    fn kept_after_a_failed_rebuild(
        built_for: fn(ash::vk::Format) -> ash::vk::Format,
        with_cache: bool,
    ) -> Option<bool> {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let test_name = "a_failed_rebuild_keeps_only_a_pipeline_that_fits";
        let (mut state, mut cache) = headless_window(test_name, &instance)?;
        let format = built_for(swapchain_format(&state));
        let id = AssetId::default();
        let pipeline = build_pipeline(&state.device, &mut cache, id, format);
        state.pipeline = Some(pipeline.expect("pipeline"));
        state.pipeline_stale = true;

        let mut world = World::new();
        cache.remove_shader(id);
        if with_cache {
            world.insert_resource(cache);
        }
        world.insert_resource(TriangleShaderId(id));
        let window = world.spawn(state).id();
        world.run_system_once(prepare_pipelines).unwrap();
        let state = world.get::<VulkanWindowState>(window).unwrap();
        assert!(state.pipeline_stale);
        Some(state.pipeline.is_some())
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device that presents headless"]
    fn a_failed_rebuild_keeps_only_a_pipeline_that_fits() {
        for with_cache in [true, false] {
            let Some(kept) = kept_after_a_failed_rebuild(|format| format, with_cache) else {
                return;
            };
            assert!(kept, "with a cache: {with_cache}");
            let another = |format| match format {
                FORMAT => ash::vk::Format::R8G8B8A8_SRGB,
                _ => FORMAT,
            };
            let kept = kept_after_a_failed_rebuild(another, with_cache);
            assert_eq!(kept, Some(false), "with a cache: {with_cache}");
        }
    }

    /// Mends a broken shader behind the cache's back, so that a pipeline shows
    /// that the shader was translated again.
    #[test]
    #[ignore = "requires a Vulkan 1.3 device that presents headless"]
    fn a_broken_shader_is_not_translated_again_until_it_changes() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let test_name = "a_broken_shader_is_not_translated_again_until_it_changes";
        let Some((state, mut cache)) = headless_window(test_name, &instance) else {
            return;
        };
        let id = AssetId::default();
        let shader = |source: String| Shader::from_wgsl(source, "triangle.wgsl");
        let mended = || shader(format!("{VERTEX} {FRAGMENT}"));
        cache.set_shader(id, shader("broken".to_string()));
        let new_cache = VulkanShaderCache::new(&state.device);
        let mut world = World::new();
        world.insert_resource(TriangleShaderId(id));
        world.insert_resource(cache);
        let window = world.spawn(state).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(prepare_pipelines);
        let mut builds = |world: &mut World| {
            schedule.run(world);
            let mut state = world.get_mut::<VulkanWindowState>(window).unwrap();
            state.pipeline.take().is_some()
        };
        assert!(!builds(&mut world));

        let mut cache = world.resource_mut::<VulkanShaderCache>();
        cache.cache.set_shader(id, mended());
        assert!(!builds(&mut world), "translated again without a change");
        world
            .resource_mut::<VulkanShaderCache>()
            .set_shader(id, mended());
        assert!(builds(&mut world), "the shader changed");

        let mut cache = world.resource_mut::<VulkanShaderCache>();
        cache.set_shader(id, shader("broken".to_string()));
        assert!(!builds(&mut world));
        let mut cache = world.resource_mut::<VulkanShaderCache>();
        cache.cache.set_shader(id, mended());
        let mut state = world.get_mut::<VulkanWindowState>(window).unwrap();
        assert_eq!(state.refused_for, Some(swapchain_format(&state)));
        state.refused_for = Some(ash::vk::Format::UNDEFINED);
        assert!(builds(&mut world), "the format changed");

        let mut cache = world.resource_mut::<VulkanShaderCache>();
        cache.set_shader(id, shader("broken".to_string()));
        assert!(!builds(&mut world));
        world.insert_resource(new_cache);
        assert!(!builds(&mut world), "the shader isn't loaded");
        let mut cache = world.resource_mut::<VulkanShaderCache>();
        cache.set_shader(id, mended());
        assert!(builds(&mut world), "the shader is loaded");
    }

    #[test]
    fn a_pipeline_stays_stale_until_built_or_its_shader_is_broken() {
        let shader = |error| Err(BuildError::Shader(error));
        let out_of_memory = VulkanError::Call {
            call: "vkCreateGraphicsPipelines",
            result: ash::vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        };
        let missing = EntryPointError::Ambiguous(naga::ShaderStage::Vertex);
        let cases: [(Result<(), BuildError>, bool); 7] = [
            (Ok(()), false),
            (
                shader(ShaderCacheError::ShaderNotLoaded(AssetId::default())),
                true,
            ),
            (shader(ShaderCacheError::ShaderImportNotYetAvailable), true),
            (
                shader(ShaderCacheError::CompilerUnavailable("busy".into())),
                true,
            ),
            (
                shader(ShaderCacheError::CreateShaderModule("broken".into())),
                false,
            ),
            (Err(BuildError::EntryPoint(missing)), false),
            (Err(BuildError::Vulkan(out_of_memory)), true),
        ];
        for (built, expected) in cases {
            assert_eq!(still_stale(&built), expected, "{built:?}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn triangle_shaders_must_have_what_the_pipeline_uses() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let log = instance.validation_log().clone();
        let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        let mut cache = VulkanShaderCache::new(&device);
        let mut build = |source: String| {
            let id = AssetId::default();
            cache.set_shader(id, Shader::from_wgsl(source, "triangle.wgsl"));
            build_pipeline(&device, &mut cache, id, FORMAT)
        };
        assert!(build(format!("{VERTEX} {FRAGMENT}")).is_ok());
        let renamed = VERTEX.replace("fn vertex", "fn vertex_main");
        let refused = build(format!("{renamed} {FRAGMENT}"));
        assert!(matches!(refused, Err(BuildError::EntryPoint(_))));
        let bound = FRAGMENT.replace("return", "_ = tint; return");
        let binding = "@group(0) @binding(0) var<uniform> tint: vec4<f32>;";
        let refused = build(format!("{binding} {VERTEX} {bound}"));
        assert!(matches!(refused, Err(BuildError::Interface(_))));

        drop((cache, device, instance));
        assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    }
}
