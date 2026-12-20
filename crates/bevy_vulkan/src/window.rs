//! Per-window Vulkan state in the sub-app: surface, swapchain, frame sync and pipeline.

use alloc::sync::Arc;

use ash::vk;
use bevy_ecs::prelude::*;
use bevy_log::{error, info};
use bevy_window::RawHandleWrapper;

use crate::device::{DeviceShared, VulkanDevice};
use crate::error::{VkResultExt, VulkanError};
use crate::frame::FrameSync;
use crate::instance::{InstanceShared, VulkanInstance};
use crate::pipeline::TrianglePipeline;
use crate::shader::VulkanShaderCache;
use crate::surface::WindowSurface;
use crate::surface_config::surface_extent_changed;
use crate::swapchain::Swapchain;

/// Rebuild reason while the surface has no area (minimized on X11).
const ZERO_AREA: &str = "surface has no area";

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

/// Present mode requested through [`PRESENT_MODE_ENV`](crate::surface_config::PRESENT_MODE_ENV).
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
    /// Frames in flight.
    pub frames: FrameSync,
    /// `None` while the window has no area.
    pub swapchain: Option<Swapchain>,
    /// Window size the swapchain was last built for.
    pub built_for_size: (u32, u32),
    /// Why the swapchain must be rebuilt, if it must; set by setup, acquire or present.
    pub rebuild_reason: Option<&'static str>,
    surface: Arc<WindowSurface>,
}

/// Creates the surface and frame sync for new windows, opening the device on first use.
pub fn create_window_states(
    mut commands: Commands,
    instance: Option<Res<VulkanInstance>>,
    device: Option<Res<VulkanDevice>>,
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
        match create_window_state(&instance.0, &mut device, &mut commands, &window.handle) {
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
) -> Result<VulkanWindowState, VulkanError> {
    let surface = Arc::new(WindowSurface::new(instance, handle)?);
    let device = match device {
        Some(device) => {
            ensure_can_present(device, &surface)?;
            device.clone()
        }
        None => {
            let created = DeviceShared::new(instance, Some(surface.surface))?;
            commands.insert_resource(VulkanDevice(created.clone()));
            commands.insert_resource(VulkanShaderCache::new(&created));
            *device = Some(created.clone());
            created
        }
    };
    Ok(VulkanWindowState {
        pipeline: None,
        frames: FrameSync::new(&device)?,
        swapchain: None,
        built_for_size: (0, 0),
        rebuild_reason: Some("new window"),
        surface,
    })
}

/// A second window may sit on a display the already-open device cannot present to.
fn ensure_can_present(device: &DeviceShared, surface: &WindowSurface) -> Result<(), VulkanError> {
    // SAFETY: the surface and the device's physical device share one instance.
    let supported = unsafe {
        device
            .instance
            .surface_fn
            .get_physical_device_surface_support(
                device.physical_device,
                device.queue_family,
                surface.surface,
            )
    }
    .during("vkGetPhysicalDeviceSurfaceSupportKHR")?;
    if supported {
        Ok(())
    } else {
        Err(VulkanError::Call {
            call: "vkGetPhysicalDeviceSurfaceSupportKHR (unsupported)",
            result: vk::Result::ERROR_INCOMPATIBLE_DISPLAY_KHR,
        })
    }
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
        // Retries for a zero-area window would log every frame.
        if state.swapchain.is_some() || reason != ZERO_AREA {
            info!("Building swapchain for window {entity}: {reason}");
        }
        let old = state.swapchain.take();
        let rebuilt = Swapchain::new(
            &device.0,
            &state.surface,
            window.physical_size,
            present_mode.0,
            old.as_ref(),
        );
        // The retired swapchain may only be destroyed after the new one is created from it.
        drop(old);
        match rebuilt {
            Ok(swapchain) => {
                // A minimized X11 window keeps its size but reports a zero extent,
                // so keep retrying until the surface has area again.
                state.rebuild_reason = swapchain.is_none().then_some(ZERO_AREA);
                state.swapchain = swapchain;
                state.built_for_size = window.physical_size;
            }
            Err(error) => error!("Swapchain rebuild failed for window {entity}: {error}"),
        }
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
    let built = swapchain.extent;
    let window_matches = (built.width, built.height) == window.physical_size;
    // Only query the surface while the window and swapchain disagree (X11 resize lag).
    if window_matches {
        return None;
    }
    match state.surface.support(device.physical_device) {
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
