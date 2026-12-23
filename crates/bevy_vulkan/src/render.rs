//! Pipeline preparation, the per-frame render system, and frame timing.

use std::time::Instant;

use bevy_asset::AssetId;
use bevy_ecs::prelude::*;
use bevy_log::{debug, error, info};
use bevy_shader::{Shader, ShaderCacheError};

use crate::commands::{record_frame, submit_frame, FrameTarget};
use crate::pipeline::TrianglePipeline;
use crate::resources::VulkanDevice;
use crate::shader::VulkanShaderCache;
use crate::timing::FrameTimeStats;
use crate::window::VulkanWindowState;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::VulkanError;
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
    device: Option<Res<VulkanDevice>>,
    shader_cache: Option<ResMut<VulkanShaderCache>>,
    shader: Res<TriangleShaderId>,
    mut windows: Query<&mut VulkanWindowState>,
    mut logged_error: Local<bool>,
) {
    let (Some(device), Some(mut shader_cache)) = (device, shader_cache) else {
        return;
    };
    if core::mem::take(&mut shader_cache.pipelines_dirty) {
        for mut state in &mut windows {
            state.pipeline_stale = true;
        }
    }
    for mut state in &mut windows {
        let Some(format) = state
            .swapchain
            .as_ref()
            .map(|swapchain| swapchain.format().format)
        else {
            continue;
        };
        let built_for = state
            .pipeline
            .as_ref()
            .map(|pipeline| pipeline.color_format);
        if built_for == Some(format) && !state.pipeline_stale {
            continue;
        }
        let built = build_pipeline(&device.0, &mut shader_cache, shader.0, format);
        state.pipeline_stale = still_stale(&built);
        match built {
            Ok(pipeline) => {
                state.pipeline = Some(pipeline);
                *logged_error = false;
            }
            Err(PipelineError::Shader(error)) if still_loading(&error) => {}
            Err(error) if !*logged_error => {
                error!("Triangle pipeline failed: {error}");
                *logged_error = true;
            }
            Err(_) => {}
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum PipelineError {
    #[error(transparent)]
    Shader(#[from] ShaderCacheError),
    #[error(transparent)]
    Vulkan(#[from] VulkanError),
}

/// Whether a window's pipeline still has an old shader after an attempt to
/// build a new one gave `built`, so the next frame should try again. A
/// shader that doesn't compile waits for its next change instead.
fn still_stale<T>(built: &Result<T, PipelineError>) -> bool {
    match built {
        Ok(_) => false,
        Err(PipelineError::Shader(error)) => still_loading(error),
        Err(PipelineError::Vulkan(_)) => true,
    }
}

fn still_loading(error: &ShaderCacheError) -> bool {
    matches!(
        error,
        ShaderCacheError::ShaderNotLoaded(_) | ShaderCacheError::ShaderImportNotYetAvailable
    )
}

fn build_pipeline(
    device: &alloc::sync::Arc<DeviceShared>,
    shader_cache: &mut VulkanShaderCache,
    shader: AssetId<Shader>,
    format: ash::vk::Format,
) -> Result<TrianglePipeline, PipelineError> {
    let module = shader_cache.cache.get(TRIANGLE_PIPELINE_ID, shader, &[])?;
    Ok(TrianglePipeline::new(device, module.module.raw(), format)?)
}

/// Acquires, records, submits and presents one frame per ready window.
pub fn render_windows(
    device: Option<Res<VulkanDevice>>,
    mut windows: Query<(Entity, &mut VulkanWindowState)>,
) {
    let Some(device) = device else {
        return;
    };
    for (entity, mut state) in &mut windows {
        if let Err(error) = render_window(&device.0, &mut state) {
            if device.0.is_lost() {
                // `report_device_loss` logs it, once for all windows.
                return;
            }
            // The rebuild replaces an image acquired but never presented, and
            // `FrameSync::begin` the semaphore its acquire signaled.
            error!("Rendering window {entity} failed: {error}");
            state.rebuild_reason = Some("render error");
        }
    }
}

fn render_window(device: &DeviceShared, state: &mut VulkanWindowState) -> Result<(), VulkanError> {
    let VulkanWindowState {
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
        pipeline: pipeline.pipeline,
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

    #[test]
    fn a_pipeline_stays_stale_until_built_or_its_shader_is_broken() {
        let shader = |error| Err(PipelineError::Shader(error));
        let out_of_memory = VulkanError::Call {
            call: "vkCreateGraphicsPipelines",
            result: ash::vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        };
        let cases: [(Result<(), PipelineError>, bool); 5] = [
            (Ok(()), false),
            (
                shader(ShaderCacheError::ShaderNotLoaded(AssetId::default())),
                true,
            ),
            (shader(ShaderCacheError::ShaderImportNotYetAvailable), true),
            (
                shader(ShaderCacheError::CreateShaderModule("broken".into())),
                false,
            ),
            (Err(PipelineError::Vulkan(out_of_memory)), true),
        ];
        for (built, expected) in cases {
            assert_eq!(still_stale(&built), expected, "{built:?}");
        }
    }
}
