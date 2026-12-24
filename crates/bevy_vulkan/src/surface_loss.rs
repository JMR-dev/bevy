//! What happens when a window's surface is lost: nothing made for it works
//! again, so the window starts over with a new one, unless it keeps losing
//! them.

use ash::vk;
use bevy_ecs::prelude::*;
use bevy_log::{error, info};
use bevy_vulkan_rhi::error::VulkanError;

use crate::window::{VulkanWindowFailed, VulkanWindowState};

/// How many surfaces a window may lose in a row, with no frame shown between.
const MAX_LOSSES_IN_A_ROW: u32 = 3;

/// The surfaces a window has lost since it last showed a frame.
#[derive(Component, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceLosses(u32);

/// Whether `error` says the surface is lost.
pub(crate) fn is_surface_lost(error: &VulkanError) -> bool {
    matches!(
        error,
        VulkanError::Call {
            result: vk::Result::ERROR_SURFACE_LOST_KHR,
            ..
        }
    )
}

/// Drops the state of windows that lost their surface, so that
/// [`create_window_states`](crate::window::create_window_states) makes it
/// again, or marks them failed after [`MAX_LOSSES_IN_A_ROW`].
pub(crate) fn drop_lost_surfaces(
    mut commands: Commands,
    windows: Query<(Entity, &VulkanWindowState, Option<&SurfaceLosses>)>,
) {
    for (entity, state, losses) in &windows {
        if !state.surface_lost || state.device.is_lost() {
            continue;
        }
        let before = losses.map_or(0, |losses| losses.0);
        let mut window = commands.entity(entity);
        window.remove::<VulkanWindowState>();
        if let Some(losses) = count_loss(before, state.has_presented) {
            info!("Window {entity} lost its surface; making a new one");
            window.insert(SurfaceLosses(losses));
        } else {
            error!(
                "Window {entity} lost {MAX_LOSSES_IN_A_ROW} surfaces in a row, \
                 so it has stopped rendering"
            );
            window.insert(VulkanWindowFailed);
        }
    }
}

/// How many surfaces a window that had lost `before` has now lost in a row,
/// or `None` if it should give up. The one it just lost ends the row if it
/// `presented`.
fn count_loss(before: u32, presented: bool) -> Option<u32> {
    let losses = if presented { 1 } else { before + 1 };
    (losses < MAX_LOSSES_IN_A_ROW).then_some(losses)
}

/// What a window that had these `losses` has lost after its setup failed too, or
/// `None` if it should give up. The setup of a window that never lost a surface
/// isn't tried again, since nothing suggests that it can work.
pub(crate) fn losses_after_failure(losses: Option<&SurfaceLosses>) -> Option<SurfaceLosses> {
    count_loss(losses?.0, false).map(SurfaceLosses)
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::RunSystemOnce;
    use bevy_vulkan_rhi::device::DeviceShared;
    use bevy_vulkan_rhi::device_request::DeviceRequest;
    use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};

    use super::*;
    use crate::test_support::headless_surface;

    #[test]
    fn only_a_lost_surface_is_replaced() {
        let failed = |result| VulkanError::Call {
            call: "vkAcquireNextImageKHR",
            result,
        };
        assert!(is_surface_lost(&failed(vk::Result::ERROR_SURFACE_LOST_KHR)));
        for other in [
            vk::Result::ERROR_OUT_OF_DATE_KHR,
            vk::Result::ERROR_DEVICE_LOST,
            vk::Result::ERROR_NATIVE_WINDOW_IN_USE_KHR,
        ] {
            assert!(!is_surface_lost(&failed(other)), "{other}");
        }
    }

    #[test]
    fn a_window_gives_up_after_losing_surfaces_in_a_row() {
        assert_eq!(count_loss(0, false), Some(1));
        assert_eq!(count_loss(1, false), Some(2));
        assert_eq!(count_loss(2, false), None);
        assert_eq!(count_loss(2, true), Some(1));
    }

    #[test]
    fn only_a_replacement_surface_is_tried_again() {
        assert_eq!(losses_after_failure(None), None);
        let [once, twice] = [1, 2].map(SurfaceLosses);
        assert_eq!(losses_after_failure(Some(&once)), Some(SurfaceLosses(2)));
        assert_eq!(losses_after_failure(Some(&twice)), None);
    }

    /// The surfaces are only marked lost, since a test can't lose one.
    #[test]
    #[ignore = "requires a Vulkan 1.3 device that presents headless"]
    fn windows_start_over_when_their_surface_is_lost() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let test_name = "windows_start_over_when_their_surface_is_lost";
        let Some(surface) = headless_surface(test_name, &instance) else {
            return;
        };
        let device = DeviceShared::new(&instance, &DeviceRequest::default(), Some(&surface))
            .expect("device");
        let mut world = World::new();
        let mut window = |surface_lost, losses| {
            let mut state =
                VulkanWindowState::new(device.clone(), surface.clone()).expect("window state");
            state.surface_lost = surface_lost;
            world.spawn((state, SurfaceLosses(losses))).id()
        };
        let [working, lost, last] = [window(false, 2), window(true, 1), window(true, 2)];
        world.run_system_once(drop_lost_surfaces).unwrap();

        assert!(world.get::<VulkanWindowState>(working).is_some());
        for (window, losses, failed) in [(lost, 2, false), (last, 2, true)] {
            assert!(world.get::<VulkanWindowState>(window).is_none());
            assert_eq!(world.get(window), Some(&SurfaceLosses(losses)));
            assert_eq!(world.get::<VulkanWindowFailed>(window).is_some(), failed);
        }
    }
}
