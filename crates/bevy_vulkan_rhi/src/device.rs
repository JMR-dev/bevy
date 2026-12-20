//! Physical device discovery and logical device creation.

use alloc::sync::Arc;

use ash::vk;
use tracing::{error, info};

use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::query::{query_device_support, DeviceSupport};
use crate::capabilities::raw_features::RawFeatureChain;
use crate::debug_names::with_c_name;
use crate::device_selection::{
    select_physical_device, DeviceCandidate, Presentation, SelectedDevice,
};
use crate::error::{VkResultExt, VulkanError};
use crate::instance::{InstanceShared, INSTANCE_API_VERSION};
use crate::surface::WindowSurface;

/// Environment variable holding a lowercase substring of the device name to prefer.
pub const ADAPTER_NAME_ENV: &str = "BEVY_VULKAN_ADAPTER_NAME";

/// Owns the logical device and its single graphics and present queue.
pub struct DeviceShared {
    pub(crate) instance: Arc<InstanceShared>,
    pub(crate) physical_device: vk::PhysicalDevice,
    pub(crate) device: ash::Device,
    pub(crate) queue: vk::Queue,
    pub(crate) queue_family: u32,
    /// `None` on a headless device, which doesn't enable `VK_KHR_swapchain`.
    swapchain_fn: Option<ash::khr::swapchain::Device>,
    /// `None` when the instance doesn't enable `VK_EXT_debug_utils`.
    pub(crate) debug_utils: Option<ash::ext::debug_utils::Device>,
    support: DeviceSupport,
    /// Device name, for logs.
    pub name: String,
}

impl DeviceShared {
    /// Picks a physical device that can present to `surface` (or any device when `None`) and opens it.
    pub fn new(
        instance: &Arc<InstanceShared>,
        surface: Option<vk::SurfaceKHR>,
    ) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: the instance is alive for the duration of the call.
        let physical_devices = unsafe { instance.instance.enumerate_physical_devices() }
            .during("vkEnumeratePhysicalDevices")?;
        let (candidates, mut supports): (Vec<_>, Vec<_>) = physical_devices
            .iter()
            .map(|&physical| describe_device(instance, physical, surface))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .unzip();
        log_device_order(&candidates);

        let name_filter = std::env::var(ADAPTER_NAME_ENV)
            .ok()
            .map(|name| name.to_lowercase());
        let presentation = match surface {
            Some(_) => Presentation::Required,
            None => Presentation::NotNeeded,
        };
        let selected = select_physical_device(&candidates, name_filter.as_deref(), presentation)?;
        let physical_device = physical_devices[selected.index];
        let name = candidates[selected.index].name.clone();
        let support = supports.swap_remove(selected.index);
        info!("Using Vulkan device {selected:?}: {name}");

        let device = create_logical_device(instance, physical_device, selected, presentation)?;
        // SAFETY: the device was created with one queue in `selected.queue_family`.
        let queue = unsafe { device.get_device_queue(selected.queue_family, 0) };
        let swapchain_fn = (presentation == Presentation::Required)
            .then(|| ash::khr::swapchain::Device::new(&instance.instance, &device));
        let debug_utils = instance
            .has_debug_utils()
            .then(|| ash::ext::debug_utils::Device::new(&instance.instance, &device));
        Ok(Arc::new(Self {
            instance: instance.clone(),
            physical_device,
            device,
            queue,
            queue_family: selected.queue_family,
            swapchain_fn,
            debug_utils,
            support,
            name,
        }))
    }
}

impl DeviceShared {
    /// The ash device, for calls this crate doesn't wrap yet.
    pub fn raw(&self) -> &ash::Device {
        &self.device
    }

    /// What the physical device offers: API version, extensions and features.
    pub fn support(&self) -> &DeviceSupport {
        &self.support
    }

    /// The physical device this device was opened on.
    pub fn physical_device(&self) -> vk::PhysicalDevice {
        self.physical_device
    }

    /// The graphics and present queue.
    ///
    /// Vulkan requires calls that use a queue to be externally synchronized, so callers
    /// must not use it from two threads at once.
    pub fn queue(&self) -> vk::Queue {
        self.queue
    }

    /// The swapchain functions, or an error on a headless device.
    pub(crate) fn swapchain_fn(&self) -> Result<&ash::khr::swapchain::Device, VulkanError> {
        self.swapchain_fn.as_ref().ok_or(VulkanError::Call {
            call: "VK_KHR_swapchain (not enabled on a headless device)",
            result: vk::Result::ERROR_EXTENSION_NOT_PRESENT,
        })
    }

    /// Names `object` for debuggers and validation messages. Does nothing when the
    /// instance doesn't enable `VK_EXT_debug_utils`.
    ///
    /// # Safety
    /// `object` must be a live handle created from this device, its queues, or its
    /// physical device.
    pub unsafe fn set_object_name<H: vk::Handle>(
        &self,
        object: H,
        name: &str,
    ) -> Result<(), VulkanError> {
        let Some(debug_utils) = &self.debug_utils else {
            return Ok(());
        };
        with_c_name(name, |c_name| {
            let info = vk::DebugUtilsObjectNameInfoEXT::default()
                .object_handle(object)
                .object_name(c_name);
            // SAFETY: the caller guarantees `object` belongs to this device, and
            // `info` points at a name that outlives the call.
            unsafe { debug_utils.set_debug_utils_object_name(&info) }
                .during("vkSetDebugUtilsObjectNameEXT")
        })
    }

    /// Fails when this device's queue can't present to `surface`, as can happen for a
    /// second window on another display.
    pub fn ensure_can_present_to(&self, surface: &WindowSurface) -> Result<(), VulkanError> {
        // SAFETY: the surface and this device's physical device share one instance.
        let supported = unsafe {
            self.instance
                .surface_fn
                .get_physical_device_surface_support(
                    self.physical_device,
                    self.queue_family,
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
}

impl Drop for DeviceShared {
    fn drop(&mut self) {
        // SAFETY: every child object holds an `Arc` to this device, so none remain;
        // waiting for idle makes sure the GPU has finished with them.
        unsafe {
            if let Err(result) = self.device.device_wait_idle() {
                error!("vkDeviceWaitIdle failed before device destruction: {result}");
            }
            self.device.destroy_device(None);
        }
    }
}

fn log_device_order(candidates: &[DeviceCandidate]) {
    for (index, candidate) in candidates.iter().enumerate() {
        info!(
            "Vulkan device {index}: {} ({:?}, API {}.{}.{})",
            candidate.name,
            candidate.device_type,
            vk::api_version_major(candidate.api_version),
            vk::api_version_minor(candidate.api_version),
            vk::api_version_patch(candidate.api_version),
        );
    }
}

fn describe_device(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    surface: Option<vk::SurfaceKHR>,
) -> Result<(DeviceCandidate, DeviceSupport), VulkanError> {
    // SAFETY: `physical` came from this instance's enumeration.
    let properties = unsafe { instance.instance.get_physical_device_properties(physical) };
    let support = query_device_support(&instance.instance, physical, INSTANCE_API_VERSION)?;
    let supports_swapchain = support
        .extension_names()
        .contains(&ash::khr::swapchain::NAME);
    let missing = baseline_features().missing_from(&support.features);
    let has = |member: &str| !missing.iter().any(|feature| feature.member == member);

    let candidate = DeviceCandidate {
        name: properties.device_name_as_c_str().map_or_else(
            |_| "<unnamed>".to_string(),
            |name| name.to_string_lossy().into_owned(),
        ),
        device_type: properties.device_type,
        api_version: properties.api_version,
        supports_swapchain,
        supports_dynamic_rendering: has("dynamicRendering"),
        supports_synchronization2: has("synchronization2"),
        supports_timeline_semaphore: has("timelineSemaphore"),
        graphics_present_queue_family: graphics_present_family(instance, physical, surface)?,
    };
    Ok((candidate, support))
}

/// The features every device this crate opens must support.
fn baseline_features() -> FeatureSet {
    let mut features = FeatureSet::default();
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
    features.enable(|f: vk::PhysicalDeviceVulkan13Features| {
        f.dynamic_rendering(true).synchronization2(true)
    });
    features
}

/// First queue family with graphics support that can also present to `surface`, if given.
fn graphics_present_family(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    surface: Option<vk::SurfaceKHR>,
) -> Result<Option<u32>, VulkanError> {
    // SAFETY: `physical` came from this instance's enumeration.
    let families = unsafe {
        instance
            .instance
            .get_physical_device_queue_family_properties(physical)
    };
    for (index, family) in (0_u32..).zip(families.iter()) {
        if !family.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
            continue;
        }
        let can_present = match surface {
            // SAFETY: the surface was created from this instance and is still alive.
            Some(surface) => unsafe {
                instance
                    .surface_fn
                    .get_physical_device_surface_support(physical, index, surface)
            }
            .during("vkGetPhysicalDeviceSurfaceSupportKHR")?,
            None => true,
        };
        if can_present {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

fn create_logical_device(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    selected: SelectedDevice,
    presentation: Presentation,
) -> Result<ash::Device, VulkanError> {
    let priorities = [1.0_f32];
    let queue_infos = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(selected.queue_family)
        .queue_priorities(&priorities)];
    // `VK_KHR_swapchain` requires the instance's surface extension, which a
    // headless instance doesn't enable.
    let extensions: &[*const core::ffi::c_char] = match presentation {
        Presentation::Required => &[ash::khr::swapchain::NAME.as_ptr()],
        Presentation::NotNeeded => &[],
    };
    let features = baseline_features();
    let mut chain = RawFeatureChain::new(features.structs());
    let mut features2 = vk::PhysicalDeviceFeatures2 {
        features: features.core(),
        p_next: chain.head(),
        ..Default::default()
    };
    let create_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_extension_names(extensions)
        .push_next(&mut features2);
    // SAFETY: selection checked that the device supports every requested feature
    // and extension; all pointers refer to locals that outlive the call.
    unsafe {
        instance
            .instance
            .create_device(physical, &create_info, None)
    }
    .during("vkCreateDevice")
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use crate::test_support::{skip, test_device};

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn opens_a_headless_device_without_validation_errors() {
        let Some(test) = test_device("opens_a_headless_device_without_validation_errors") else {
            return;
        };
        assert!(test.device.swapchain_fn().is_err());
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn names_a_queue_without_validation_errors() {
        let Some(test) = test_device("names_a_queue_without_validation_errors") else {
            return;
        };
        let long_name = "graphics queue ".repeat(10);
        for name in ["graphics queue", long_name.as_str()] {
            // SAFETY: the queue belongs to this device.
            let named = unsafe { test.device.set_object_name(test.device.queue(), name) };
            assert!(named.is_ok(), "{named:?}");
        }
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn reports_an_expected_validation_error() {
        const TEST: &str = "reports_an_expected_validation_error";
        let Some(mut test) = test_device(TEST) else {
            return;
        };
        if !test.validation_enabled() {
            skip(TEST, &"the validation layer is off");
            return test.finish();
        }
        let info = vk::BufferCreateInfo::default()
            .size(0)
            .usage(vk::BufferUsageFlags::TRANSFER_DST);
        // SAFETY: deliberately invalid; the layer's stateless check reports the size
        // and doesn't pass the call on to the driver.
        let created = unsafe { test.device.raw().create_buffer(&info, None) };
        if let Ok(buffer) = created {
            // SAFETY: the buffer was never used.
            unsafe { test.device.raw().destroy_buffer(buffer, None) };
        }
        test.expect_validation_error("VUID-VkBufferCreateInfo-size-00912");
        test.finish();
    }
}
