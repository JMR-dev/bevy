//! Per-window Vulkan state in the sub-app: surface, swapchain, frame sync and pipeline.

use alloc::boxed::Box;
use alloc::sync::Arc;

use ash::vk;
use bevy_ecs::prelude::*;
use bevy_log::{error, info};
use bevy_window::RawHandleWrapper;

use crate::open_device::open_device;
use crate::pipeline::TrianglePipeline;
use crate::present_timing::{low_latency_enabled, PresentTiming, PresentTimingRequested};
use crate::resources::{VulkanDevice, VulkanInstance};
use crate::shader::VulkanShaderCache;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::frame::FrameSync;
use bevy_vulkan_rhi::instance::InstanceShared;
use bevy_vulkan_rhi::surface::{WindowOwner, WindowSurface};
use bevy_vulkan_rhi::surface_config::surface_extent_changed;
use bevy_vulkan_rhi::swapchain::{Swapchain, SwapchainDesc};

/// Rebuild reason while the surface has no area (minimized on X11).
const ZERO_AREA: &str = "surface has no area";

/// Rebuild reason after an attempt failed, which left no swapchain.
const LAST_BUILD_FAILED: &str = "the last build failed";

/// A window copied from the main world each frame.
#[derive(Component)]
pub struct ExtractedVulkanWindow {
    /// Handles to the native window; cloning keeps the window alive.
    pub handle: RawHandleWrapper,
    /// Size in physical pixels.
    pub physical_size: (u32, u32),
}

/// Marks a window whose Vulkan setup failed, so it is not retried every frame.
#[derive(Component)]
pub struct VulkanWindowFailed;

/// Present mode requested through [`PRESENT_MODE_ENV`](bevy_vulkan_rhi::surface_config::PRESENT_MODE_ENV).
#[derive(Resource, Clone, Copy, Default)]
pub struct RequestedPresentMode(pub Option<vk::PresentModeKHR>);

/// Everything Vulkan keeps for one window.
///
/// Every object here waits for the device to go idle before destroying itself, and
/// `Arc` links keep each parent (surface, device) alive until its children are gone.
#[derive(Component)]
pub struct VulkanWindowState {
    /// Built once the swapchain format and the shader are known.
    pub pipeline: Option<TrianglePipeline>,
    /// Whether the shader changed since [`Self::pipeline`] was built.
    pub pipeline_stale: bool,
    /// Frames in flight.
    pub frames: FrameSync,
    /// `None` while the window has no area.
    pub swapchain: Option<Swapchain>,
    /// Window size the swapchain was last built for.
    pub built_for_size: (u32, u32),
    /// Why the swapchain must be rebuilt, if it must; set by setup, acquire or present.
    pub rebuild_reason: Option<&'static str>,
    /// Present IDs, waits and low latency, when asked for and offered.
    pub timing: Option<PresentTiming>,
    surface: Arc<WindowSurface>,
}

/// Creates the surface and frame sync for new windows, opening the device on first use.
pub fn create_window_states(
    mut commands: Commands,
    instance: Option<Res<VulkanInstance>>,
    device: Option<Res<VulkanDevice>>,
    timing: Res<PresentTimingRequested>,
    windows: Query<
        (Entity, &ExtractedVulkanWindow),
        (Without<VulkanWindowState>, Without<VulkanWindowFailed>),
    >,
) {
    let Some(instance) = instance else {
        return;
    };
    let mut device = device.map(|device| device.0.clone());
    for (entity, window) in &windows {
        let created = create_window_state(
            &instance.0,
            &mut device,
            &mut commands,
            &window.handle,
            *timing,
        );
        match created {
            Ok(state) => {
                commands.entity(entity).insert(state);
            }
            Err(error) => {
                error!("Vulkan setup failed for window {entity}: {error}");
                commands.entity(entity).insert(VulkanWindowFailed);
            }
        }
    }
}

fn create_window_state(
    instance: &Arc<InstanceShared>,
    device: &mut Option<Arc<DeviceShared>>,
    commands: &mut Commands,
    handle: &RawHandleWrapper,
    timing: PresentTimingRequested,
) -> Result<VulkanWindowState, VulkanError> {
    let owner: WindowOwner = Box::new(handle.clone());
    // SAFETY: `handle` comes from a live Bevy window, and the cloned `RawHandleWrapper`
    // stored as the owner keeps that window alive; the instance was created for the
    // app's display.
    let surface = unsafe {
        WindowSurface::new(
            instance,
            handle.get_display_handle(),
            handle.get_window_handle(),
            owner,
        )
    }?;
    let surface = Arc::new(surface);
    let device = match device {
        Some(device) => {
            device.ensure_can_present_to(&surface)?;
            device.clone()
        }
        None => {
            let created = open_device(instance, Some(&surface), timing)?;
            commands.insert_resource(VulkanDevice(created.clone()));
            commands.insert_resource(VulkanShaderCache::new(&created));
            *device = Some(created.clone());
            created
        }
    };
    Ok(VulkanWindowState {
        pipeline: None,
        pipeline_stale: false,
        frames: FrameSync::new(&device)?,
        swapchain: None,
        built_for_size: (0, 0),
        rebuild_reason: Some("new window"),
        timing: PresentTiming::new(&device)?,
        surface,
    })
}

/// Builds or rebuilds swapchains for windows that are new, resized or out of date.
pub fn prepare_swapchains(
    device: Option<Res<VulkanDevice>>,
    present_mode: Res<RequestedPresentMode>,
    mut windows: Query<(Entity, &ExtractedVulkanWindow, &mut VulkanWindowState)>,
) {
    let Some(device) = device else {
        return;
    };
    for (entity, window, mut state) in &mut windows {
        let Some(reason) = rebuild_reason(&device.0, window, &state) else {
            continue;
        };
        // These retry every frame, which would log every frame.
        let retrying = [ZERO_AREA, LAST_BUILD_FAILED].contains(&reason);
        if state.swapchain.is_some() || !retrying {
            info!("Building swapchain for window {entity}: {reason}");
        }
        let mut old = state.swapchain.take();
        if let (Some(timing), Some(old)) = (&state.timing, &old) {
            timing.report(old);
        }
        let desc = SwapchainDesc {
            present_mode: present_mode.0,
            low_latency: low_latency_enabled(&device.0),
            ..SwapchainDesc::default()
        };
        let rebuilt = Swapchain::with_desc(
            &device.0,
            &state.surface,
            window.physical_size,
            &desc,
            old.as_mut(),
        );
        // The retired swapchain may only be destroyed after the new one is created from it.
        drop(old);
        let rebuilt = rebuilt.and_then(|swapchain| {
            if let (Some(timing), Some(swapchain)) = (&state.timing, &swapchain) {
                timing.configure(swapchain)?;
            }
            Ok(swapchain)
        });
        state.rebuild_reason = retry_reason(&rebuilt);
        match rebuilt {
            Ok(swapchain) => {
                state.swapchain = swapchain;
                state.built_for_size = window.physical_size;
            }
            // `report_device_loss` logs it, once for all windows.
            Err(_) if device.0.is_lost() => return,
            Err(_) if reason == LAST_BUILD_FAILED => {}
            Err(error) => error!("Swapchain rebuild failed for window {entity}: {error}"),
        }
    }
}

/// Why to build again next frame after a build that gave `built`, if it
/// left the window without a swapchain.
fn retry_reason<T, E>(built: &Result<Option<T>, E>) -> Option<&'static str> {
    match built {
        Ok(Some(_)) => None,
        // A minimized X11 window keeps its size but reports a zero extent,
        // so keep retrying until the surface has area again.
        Ok(None) => Some(ZERO_AREA),
        Err(_) => Some(LAST_BUILD_FAILED),
    }
}

/// Why this window's swapchain needs building now, if it does.
fn rebuild_reason(
    device: &DeviceShared,
    window: &ExtractedVulkanWindow,
    state: &VulkanWindowState,
) -> Option<&'static str> {
    if let Some(reason) = state.rebuild_reason {
        return Some(reason);
    }
    if state.built_for_size != window.physical_size {
        return Some("window resized");
    }
    let swapchain = state.swapchain.as_ref()?;
    let built = swapchain.extent();
    let window_matches = (built.width, built.height) == window.physical_size;
    // Only query the surface while the window and swapchain disagree (X11 resize lag).
    if window_matches {
        return None;
    }
    match state.surface.support(device) {
        Ok(support) if surface_extent_changed(support.capabilities.current_extent, built) => {
            Some("surface extent changed")
        }
        Ok(_) => None,
        Err(error) => {
            error!("Surface query failed: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_that_left_no_swapchain_is_retried() {
        let built: [Result<Option<()>, ()>; 3] = [Ok(Some(())), Ok(None), Err(())];
        assert_eq!(
            built.each_ref().map(retry_reason),
            [None, Some(ZERO_AREA), Some(LAST_BUILD_FAILED)]
        );
    }
}
