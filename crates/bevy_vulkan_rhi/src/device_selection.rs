//! Pure physical-device selection, kept free of Vulkan calls so it can be unit tested.

use ash::vk;

/// What the backend needs to know about one physical device to decide whether to use it.
#[derive(Clone, Debug)]
pub struct DeviceCandidate {
    /// Device name as reported by the driver.
    pub name: String,
    /// Discrete, integrated, virtual, CPU or other.
    pub device_type: vk::PhysicalDeviceType,
    /// Highest Vulkan API version the device supports, for logs.
    pub api_version: u32,
    /// Whether the device passed `validate_request` for the device request.
    pub meets_request: bool,
}

/// The device the backend should open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedDevice {
    /// Index into the candidate list, which matches the loader's enumeration order.
    pub index: usize,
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
    /// No candidate meets the device request.
    #[error("no Vulkan device meets the device request; the log names what each lacks")]
    NoSuitableDevice,
}

/// Picks the best device that meets the request.
///
/// `name_filter` is a lowercase substring matched against device names, mirroring
/// `WGPU_ADAPTER_NAME`. When no suitable device matches it, the best suitable device is used.
pub fn select_physical_device(
    candidates: &[DeviceCandidate],
    name_filter: Option<&str>,
) -> Result<SelectedDevice, DeviceSelectionError> {
    let suitable: Vec<(usize, &DeviceCandidate)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.meets_request)
        .collect();

    let named = name_filter.and_then(|filter| {
        suitable
            .iter()
            .find(|(_, candidate)| candidate.name.to_lowercase().contains(filter))
    });

    let chosen = named.or_else(|| {
        suitable.iter().max_by_key(|(index, candidate)| {
            // Earlier enumeration order wins a tie, so negate the index.
            (device_type_rank(candidate.device_type), -(*index as i64))
        })
    });

    chosen
        .map(|(index, _)| SelectedDevice { index: *index })
        .ok_or(DeviceSelectionError::NoSuitableDevice)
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
            meets_request: true,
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
        let selected = select_physical_device(&optimus_pair(), None).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn name_filter_overrides_device_type_preference() {
        let selected = select_physical_device(&optimus_pair(), Some("intel")).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn unmatched_name_filter_falls_back_to_best_device() {
        let selected = select_physical_device(&optimus_pair(), Some("radeon")).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn name_filter_ignores_unsuitable_devices() {
        let mut devices = optimus_pair();
        devices[0].meets_request = false;
        let selected = select_physical_device(&devices, Some("intel")).unwrap();
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn skips_devices_that_miss_the_request() {
        let mut devices = optimus_pair();
        devices[1].meets_request = false;
        let selected = select_physical_device(&devices, None).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn earlier_device_wins_a_tie() {
        let devices = vec![
            capable("first", vk::PhysicalDeviceType::DISCRETE_GPU),
            capable("second", vk::PhysicalDeviceType::DISCRETE_GPU),
        ];
        let selected = select_physical_device(&devices, None).unwrap();
        assert_eq!(selected.index, 0);
    }

    #[test]
    fn errors_when_nothing_is_suitable() {
        let mut devices = optimus_pair();
        for device in &mut devices {
            device.meets_request = false;
        }
        assert_eq!(
            select_physical_device(&devices, None),
            Err(DeviceSelectionError::NoSuitableDevice)
        );
    }
}
