//! Pure physical-device selection, kept free of Vulkan calls so it can be unit tested.

use ash::vk;

/// What the backend needs to know about one physical device to decide whether to use it.
#[derive(Clone, Debug)]
pub struct DeviceCandidate {
    /// Device name as reported by the driver.
    pub name: String,
    /// Discrete, integrated, virtual, CPU or other.
    pub device_type: vk::PhysicalDeviceType,
    /// Highest Vulkan API version the device supports.
    pub api_version: u32,
    /// Whether `VK_KHR_swapchain` is available.
    pub supports_swapchain: bool,
    /// Whether the 1.3 `dynamicRendering` feature is available.
    pub supports_dynamic_rendering: bool,
    /// Whether the 1.3 `synchronization2` feature is available.
    pub supports_synchronization2: bool,
    /// Whether the 1.2 `timelineSemaphore` feature is available.
    pub supports_timeline_semaphore: bool,
    /// A queue family that supports both graphics and presenting to the target surface.
    pub graphics_present_queue_family: Option<u32>,
}

/// The device the backend should open, and the queue family to use on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedDevice {
    /// Index into the candidate list, which matches the loader's enumeration order.
    pub index: usize,
    /// Queue family used for both graphics and present.
    pub queue_family: u32,
}

/// Whether the device must be able to present to a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// The device needs `VK_KHR_swapchain` and a queue that can present.
    Required,
    /// Headless use: no swapchain support is needed.
    NotNeeded,
}

/// Why no device could be selected.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeviceSelectionError {
    /// No candidate meets the Vulkan 1.3 baseline and can present to the surface.
    #[error("no Vulkan device supports the 1.3 baseline and can present to this window")]
    NoSuitableDevice,
}

/// Picks the best suitable device.
///
/// `name_filter` is a lowercase substring matched against device names, mirroring
/// `WGPU_ADAPTER_NAME`. When no suitable device matches it, the best suitable device is used.
pub fn select_physical_device(
    candidates: &[DeviceCandidate],
    name_filter: Option<&str>,
    presentation: Presentation,
) -> Result<SelectedDevice, DeviceSelectionError> {
    let suitable: Vec<(usize, &DeviceCandidate, u32)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let queue_family = suitable_queue_family(candidate, presentation)?;
            Some((index, candidate, queue_family))
        })
        .collect();

    let named = name_filter.and_then(|filter| {
        suitable
            .iter()
            .find(|(_, candidate, _)| candidate.name.to_lowercase().contains(filter))
    });

    let chosen = named.or_else(|| {
        suitable.iter().max_by_key(|(index, candidate, _)| {
            // Earlier enumeration order wins a tie, so negate the index.
            (device_type_rank(candidate.device_type), -(*index as i64))
        })
    });

    chosen
        .map(|(index, _, queue_family)| SelectedDevice {
            index: *index,
            queue_family: *queue_family,
        })
        .ok_or(DeviceSelectionError::NoSuitableDevice)
}

/// Returns the graphics and present queue family if the device meets the baseline.
fn suitable_queue_family(candidate: &DeviceCandidate, presentation: Presentation) -> Option<u32> {
    let can_swapchain = presentation == Presentation::NotNeeded || candidate.supports_swapchain;
    let meets_baseline = candidate.api_version >= vk::API_VERSION_1_3
        && can_swapchain
        && candidate.supports_dynamic_rendering
        && candidate.supports_synchronization2
        && candidate.supports_timeline_semaphore;
    if meets_baseline {
        candidate.graphics_present_queue_family
    } else {
        None
    }
}

fn device_type_rank(device_type: vk::PhysicalDeviceType) -> u8 {
    match device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => 4,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 3,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::CPU => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capable(name: &str, device_type: vk::PhysicalDeviceType) -> DeviceCandidate {
        DeviceCandidate {
            name: name.to_string(),
            device_type,
            api_version: vk::API_VERSION_1_3,
            supports_swapchain: true,
            supports_dynamic_rendering: true,
            supports_synchronization2: true,
            supports_timeline_semaphore: true,
            graphics_present_queue_family: Some(0),
        }
    }

    fn optimus_pair() -> Vec<DeviceCandidate> {
        vec![
            capable("Intel(R) Graphics", vk::PhysicalDeviceType::INTEGRATED_GPU),
            capable(
                "NVIDIA GeForce RTX 4070 Laptop GPU",
                vk::PhysicalDeviceType::DISCRETE_GPU,
            ),
        ]
    }

    #[test]
    fn prefers_discrete_over_integrated() {
        let selected =
            select_physical_device(&optimus_pair(), None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn name_filter_overrides_device_type_preference() {
        let selected =
            select_physical_device(&optimus_pair(), Some("intel"), Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn unmatched_name_filter_falls_back_to_best_device() {
        let selected =
            select_physical_device(&optimus_pair(), Some("radeon"), Presentation::Required)
                .unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn name_filter_ignores_unsuitable_devices() {
        let mut devices = optimus_pair();
        devices[0].supports_dynamic_rendering = false;
        let selected =
            select_physical_device(&devices, Some("intel"), Presentation::Required).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn skips_devices_missing_a_baseline_feature() {
        let mut devices = optimus_pair();
        devices[1].supports_synchronization2 = false;
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn skips_devices_below_vulkan_1_3() {
        let mut devices = optimus_pair();
        devices[1].api_version = vk::API_VERSION_1_2;
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn skips_devices_that_cannot_present() {
        let mut devices = optimus_pair();
        devices[1].graphics_present_queue_family = None;
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn reports_the_chosen_queue_family() {
        let mut devices = optimus_pair();
        devices[1].graphics_present_queue_family = Some(2);
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.queue_family, 2);
    }

    #[test]
    fn earlier_device_wins_a_tie() {
        let devices = vec![
            capable("first", vk::PhysicalDeviceType::DISCRETE_GPU),
            capable("second", vk::PhysicalDeviceType::DISCRETE_GPU),
        ];
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn presenting_skips_devices_without_swapchain_support() {
        let mut devices = optimus_pair();
        devices[1].supports_swapchain = false;
        let selected = select_physical_device(&devices, None, Presentation::Required).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn headless_accepts_devices_without_swapchain_support() {
        let mut devices = optimus_pair();
        devices[1].supports_swapchain = false;
        let selected = select_physical_device(&devices, None, Presentation::NotNeeded).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn errors_when_nothing_is_suitable() {
        let mut devices = optimus_pair();
        for device in &mut devices {
            device.supports_timeline_semaphore = false;
        }
        assert_eq!(
            select_physical_device(&devices, None, Presentation::Required),
            Err(DeviceSelectionError::NoSuitableDevice)
        );
    }
}
