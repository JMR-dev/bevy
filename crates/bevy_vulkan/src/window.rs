//! Per-window Vulkan state in the sub-app: surface, swapchain, frame sync and pipeline.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::sync::Arc;

use ash::vk;
use bevy_ecs::prelude::*;
use bevy_log::{error, info, warn};
use bevy_window::RawHandleWrapper;

use crate::open_device::open_device;
use crate::pipeline::TrianglePipeline;
use crate::present_timing::{low_latency_enabled, PresentTiming, PresentTimingRequested};
use crate::resources::{VulkanDevice, VulkanInstance};
use crate::shader::VulkanShaderCache;
use crate::surface_loss::{is_surface_lost, losses_after_failure, SurfaceLosses};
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

/// Marks a window whose Vulkan setup failed, or that kept losing its surface,
/// so it is not retried every frame.
#[derive(Component)]
pub struct VulkanWindowFailed;

/// Present mode requested through [`PRESENT_MODE_ENV`](bevy_vulkan_rhi::surface_config::PRESENT_MODE_ENV).
#[derive(Resource, Clone, Copy, Default)]
pub struct RequestedPresentMode(pub Option<vk::PresentModeKHR>);

/// Everything Vulkan keeps for one window.
///
/// Every object here waits for the device to go idle before destroying itself, and
/// `Arc` links keep each parent (surface, device) alive until its children are gone.
///
/// They all belong to one device, so only the plugin can replace them:
///
/// ```compile_fail,E0616
/// fn swap(a: &mut bevy_vulkan::window::VulkanWindowState,
///         b: &mut bevy_vulkan::window::VulkanWindowState) {
///     core::mem::swap(&mut a.swapchain, &mut b.swapchain);
/// }
/// ```
#[derive(Component)]
pub struct VulkanWindowState {
    /// The device everything here was made on.
    pub(crate) device: Arc<DeviceShared>,
    /// Built once the swapchain format and the shader are known.
    pub(crate) pipeline: Option<TrianglePipeline>,
    /// Whether the shader changed since [`Self::pipeline`] was built.
    pub(crate) pipeline_stale: bool,
    /// The format a pipeline couldn't be built for, because the shader is
    /// broken. Until the shader or the format changes, trying again is no use.
    pub(crate) refused_for: Option<vk::Format>,
    /// Frames in flight.
    pub(crate) frames: FrameSync,
    /// `None` while the window has no area.
    pub(crate) swapchain: Option<Swapchain>,
    /// Window size the swapchain was last built for.
    built_for_size: (u32, u32),
    /// Why the swapchain must be rebuilt, if it must; set by setup, acquire or present.
    pub(crate) rebuild_reason: Option<&'static str>,
    /// What the last failed build reported, so that retries that fail the
    /// same way aren't logged every frame.
    build_failure: Option<String>,
    /// Whether a call reported the surface lost, so everything here must go.
    pub(crate) surface_lost: bool,
    /// Whether the surface ever took a frame.
    pub(crate) has_presented: bool,
    /// Present IDs, waits and low latency, when asked for and offered.
    pub(crate) timing: Option<PresentTiming>,
    surface: Arc<WindowSurface>,
}

impl VulkanWindowState {
    /// State for a window with no swapchain yet.
    pub(crate) fn new(
        device: Arc<DeviceShared>,
        surface: Arc<WindowSurface>,
    ) -> Result<Self, VulkanError> {
        Ok(Self {
            pipeline: None,
            pipeline_stale: false,
            refused_for: None,
            frames: FrameSync::new(&device)?,
            swapchain: None,
            built_for_size: (0, 0),
            rebuild_reason: Some("new window"),
            build_failure: None,
            surface_lost: false,
            has_presented: false,
            timing: PresentTiming::new(&device)?,
            surface,
            device,
        })
    }
}

/// Creates the surface and frame sync for new windows, opening the device on first use.
/// Tries again next frame if replacing a lost surface fails, but not forever.
pub(crate) fn create_window_states(
    mut commands: Commands,
    instance: Option<Res<VulkanInstance>>,
    device: Option<Res<VulkanDevice>>,
    timing: Res<PresentTimingRequested>,
    windows: Query<
        (Entity, &ExtractedVulkanWindow, Option<&SurfaceLosses>),
        (Without<VulkanWindowState>, Without<VulkanWindowFailed>),
    >,
) {
    let Some(instance) = instance else {
        return;
    };
    let mut device = device.map(|device| device.0.clone());
    for (entity, window, losses) in &windows {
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
                if let Some(losses) = losses_after_failure(losses) {
                    warn!("Replacing the surface of window {entity} failed: {error}");
                    commands.entity(entity).insert(losses);
                } else {
                    error!("Vulkan setup failed for window {entity}: {error}");
                    commands.entity(entity).insert(VulkanWindowFailed);
                }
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
    VulkanWindowState::new(device, surface)
}

/// Builds or rebuilds swapchains for windows that are new, resized or out of date.
/// Skips windows whose device was lost.
pub fn prepare_swapchains(
    present_mode: Res<RequestedPresentMode>,
    mut windows: Query<(Entity, &ExtractedVulkanWindow, &mut VulkanWindowState)>,
) {
    for (entity, window, mut state) in &mut windows {
        if state.device.is_lost() {
            continue;
        }
        let Some(reason) = rebuild_reason(window, &state) else {
            continue;
        };
        let device = state.device.clone();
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
            low_latency: low_latency_enabled(&device),
            ..SwapchainDesc::default()
        };
        let rebuilt = Swapchain::with_desc(
            &device,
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
                state.build_failure = None;
            }
            // `report_device_loss` logs it, once for all its windows.
            Err(_) if device.is_lost() => {}
            Err(error) => note_failed_build(entity, &mut state, &error),
        }
    }
}

/// Logs why a build failed, unless the last one failed the same way.
fn note_failed_build(entity: Entity, state: &mut VulkanWindowState, error: &VulkanError) {
    state.surface_lost = is_surface_lost(error);
    let failure = Some(error.to_string());
    if state.build_failure != failure {
        error!("Swapchain rebuild failed for window {entity}: {error}");
        state.build_failure = failure;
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
    match state.surface.support(&state.device) {
        Ok(support) if surface_extent_changed(support.capabilities.current_extent, built) => {
            Some("surface extent changed")
        }
        Ok(_) => None,
        // The build queries the surface too, and handles what is wrong with it.
        Err(error) => {
            warn!("Surface query failed: {error}");
            Some("surface query failed")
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
