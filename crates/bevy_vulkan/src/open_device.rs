//! Opening the device, with what the plugin wants and the device offers.

use alloc::sync::Arc;

use ash::vk;
use bevy_log::{info, warn};

use bevy_vulkan_rhi::capabilities::query::DeviceSupport;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::device_request::DeviceRequest;
use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::instance::InstanceShared;
use bevy_vulkan_rhi::surface::WindowSurface;

use crate::present_timing::{low_latency_enabled, PresentTimingRequested};

/// Opens the best device, one that can present to `surface` if there is
/// one. It bounds what shaders and vertex fetches access as well as it can,
/// and has as much present timing as it offers when `timing` asks for it.
/// Neither changes which device is used.
pub fn open_device(
    instance: &Arc<InstanceShared>,
    surface: Option<&WindowSurface>,
    timing: PresentTimingRequested,
) -> Result<Arc<DeviceShared>, VulkanError> {
    let device = DeviceShared::new_with(instance, |support| request(support, timing), surface)?;
    if timing.0 {
        if device.enabled_features().is_on("presentWait") {
            let low_latency = low_latency_enabled(&device);
            info!("Present timing on (low latency: {low_latency})");
        } else {
            let name = &device.name;
            warn!("{name} offers no present timing; presenting without it");
        }
    }
    Ok(device)
}

/// A request that a device with `support` always meets, if any does.
fn request(support: &DeviceSupport, timing: PresentTimingRequested) -> DeviceRequest {
    let mut request = DeviceRequest::default();
    add_robust_access(&mut request, support);
    if timing.0 {
        add_present_timing(&mut request, support);
    }
    request
}

/// Keeps accesses past the end of buffers, vertex buffers and images from
/// reaching other memory.
fn add_robust_access(request: &mut DeviceRequest, support: &DeviceSupport) {
    // Every Vulkan 1.3 device has these two.
    request
        .features
        .enable_core(|f| f.robust_buffer_access(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.robust_image_access(true));
    let buffers = support.features.is_on("robustBufferAccess2");
    let images = support.features.is_on("robustImageAccess2");
    if buffers || images {
        request.extensions.push(ash::ext::robustness2::NAME);
        request
            .features
            .enable(|f: vk::PhysicalDeviceRobustness2FeaturesEXT| {
                f.robust_buffer_access2(buffers)
                    .robust_image_access2(images)
            });
    }
}

/// Adds present IDs, present waits and changed regions if `support` has all
/// of them, and then low latency mode if it has that.
fn add_present_timing(request: &mut DeviceRequest, support: &DeviceSupport) {
    let extensions = [
        ash::khr::present_id::NAME,
        ash::khr::present_wait::NAME,
        ash::khr::incremental_present::NAME,
    ];
    let offered = support.extension_names();
    let offers_timing = extensions.iter().all(|name| offered.contains(name))
        && support.features.is_on("presentId")
        && support.features.is_on("presentWait");
    if !offers_timing {
        return;
    }
    request.extensions.extend(extensions);
    if offered.contains(&ash::nv::low_latency2::NAME) {
        request.extensions.push(ash::nv::low_latency2::NAME);
    }
    request
        .features
        .enable(|f: vk::PhysicalDevicePresentIdFeaturesKHR| f.present_id(true));
    request
        .features
        .enable(|f: vk::PhysicalDevicePresentWaitFeaturesKHR| f.present_wait(true));
}

#[cfg(test)]
mod tests {
    use bevy_vulkan_rhi::instance::InstanceOptions;

    use super::*;

    /// Opens a device, and checks it has each of `wanted` it offers.
    fn assert_has_what_it_offers(timing: bool, wanted: &[&str]) {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let log = instance.validation_log().clone();
        let device = open_device(&instance, None, PresentTimingRequested(timing)).expect("device");
        for feature in wanted {
            assert_eq!(
                device.enabled_features().is_on(feature),
                device.support().features.is_on(feature),
                "{feature}"
            );
        }
        drop((device, instance));
        assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn devices_bound_what_shaders_access() {
        let wanted = [
            "robustBufferAccess",
            "robustImageAccess",
            "robustBufferAccess2",
            "robustImageAccess2",
        ];
        assert_has_what_it_offers(false, &wanted);
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn devices_get_the_present_timing_they_offer() {
        assert_has_what_it_offers(true, &["presentId", "presentWait"]);
    }
}
