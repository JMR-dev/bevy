//! Choosing the physical device that best meets a request, and opening it.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_char;
use core::sync::atomic::AtomicBool;

use ash::vk;
use tracing::info;

use super::extension_fns::ExtensionFns;
use super::extension_versions::ExtensionVersions;
use super::maintain::TimelineRegistry;
use super::queue::Queue;
use super::workarounds::Workarounds;
use super::DeviceShared;
use crate::capabilities::capability::ResolvedFeatures;
use crate::capabilities::feature_rules::unrobust_update;
use crate::capabilities::query::{query_device_support, DeviceSupport};
use crate::capabilities::raw_features::RawFeatureChain;
use crate::device_request::{
    validate_request, DeviceRequest, DeviceRequestError, RequestContext, ValidatedRequest,
};
use crate::device_selection::{select_physical_device, DeviceCandidate, Presentation};
use crate::error::{VkResultExt, VulkanError};
use crate::instance::{InstanceShared, INSTANCE_API_VERSION};
use crate::queue_selection::{QueueAssignment, QueueFamily};
use crate::sampler::LiveSamplers;
use crate::sparse::SparseSpace;
use crate::surface::WindowSurface;

/// Environment variable holding a lowercase substring of the device name to prefer.
pub const ADAPTER_NAME_ENV: &str = "BEVY_VULKAN_ADAPTER_NAME";

/// One physical device, what it offers, and whether it meets the request.
struct Evaluated {
    physical: vk::PhysicalDevice,
    candidate: DeviceCandidate,
    support: DeviceSupport,
    validated: Result<ValidatedRequest, DeviceRequestError>,
}

impl DeviceShared {
    /// Opens the best device that meets `request` and, given a `surface`, can
    /// present to it. Devices that can't are logged with the reason.
    pub fn new(
        instance: &Arc<InstanceShared>,
        request: &DeviceRequest,
        surface: Option<&WindowSurface>,
    ) -> Result<Arc<Self>, VulkanError> {
        Self::new_with(instance, |_| request.clone(), surface)
    }

    /// As [`Self::new`], with each device's request made from what it
    /// offers, for what is worth having but not required.
    pub fn new_with(
        instance: &Arc<InstanceShared>,
        request_for: impl Fn(&DeviceSupport) -> DeviceRequest,
        surface: Option<&WindowSurface>,
    ) -> Result<Arc<Self>, VulkanError> {
        if let Some(surface) = surface {
            surface.check_instance(instance)?;
        }
        // SAFETY: the instance is alive for the duration of the call.
        let physical_devices = unsafe { instance.instance.enumerate_physical_devices() }
            .during("vkEnumeratePhysicalDevices")?;
        let mut evaluated = physical_devices
            .iter()
            .map(|&physical| evaluate(instance, physical, &request_for, surface))
            .collect::<Result<Vec<_>, _>>()?;
        let candidates: Vec<DeviceCandidate> = evaluated
            .iter()
            .map(|device| device.candidate.clone())
            .collect();
        log_device_order(&candidates);

        let name_filter = std::env::var(ADAPTER_NAME_ENV)
            .ok()
            .map(|name| name.to_lowercase());
        let selected = select_physical_device(&candidates, name_filter.as_deref())?;
        let chosen = evaluated.swap_remove(selected.index);
        let validated = chosen
            .validated
            .expect("selection only picks devices that met the request");
        info!(
            "Using Vulkan device {}: {}",
            selected.index, chosen.candidate.name
        );
        open(
            instance,
            chosen.physical,
            chosen.candidate.name,
            chosen.support,
            validated,
        )
    }
}

fn evaluate(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    request_for: &impl Fn(&DeviceSupport) -> DeviceRequest,
    surface: Option<&WindowSurface>,
) -> Result<Evaluated, VulkanError> {
    // SAFETY: `physical` came from this instance's enumeration.
    let properties = unsafe { instance.instance.get_physical_device_properties(physical) };
    let name = properties.device_name_as_c_str().map_or_else(
        |_| "<unnamed>".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let support = query_device_support(
        &instance.instance,
        physical,
        INSTANCE_API_VERSION,
        instance.enabled_layers(),
    )?;
    let families = queue_families(instance, physical, surface)?;
    let validated = validate_request(&RequestContext {
        request: &request_for(&support),
        support: &support,
        families: &families,
        instance_extensions: instance.enabled_extensions(),
        presentation: match surface {
            Some(_) => Presentation::Required,
            None => Presentation::NotNeeded,
        },
    })
    .and_then(|validated| check_robust_updates(instance, physical, validated));
    if let Err(error) = &validated {
        info!("Vulkan device {name} doesn't meet the request: {error}");
    }
    let candidate = DeviceCandidate {
        name,
        device_type: properties.device_type,
        api_version: properties.api_version,
        meets_request: validated.is_ok(),
    };
    Ok(Evaluated {
        physical,
        candidate,
        support,
        validated,
    })
}

/// Passes `validated` through unless its features need `physical` to keep
/// buffers updated after binding robust, and it can't.
fn check_robust_updates(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    validated: ValidatedRequest,
) -> Result<ValidatedRequest, DeviceRequestError> {
    let mut vulkan12 = vk::PhysicalDeviceVulkan12Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut vulkan12);
    // SAFETY: `physical` came from this instance's enumeration, and a device
    // that meets a request has at least Vulkan 1.3.
    unsafe {
        instance
            .instance
            .get_physical_device_properties2(physical, &mut properties);
    }
    let stay_robust = vulkan12.robust_buffer_access_update_after_bind == vk::TRUE;
    match unrobust_update(&validated.features, stay_robust) {
        Some((robustness, update)) => Err(DeviceRequestError::Exclusive(robustness, update)),
        None => Ok(validated),
    }
}

/// Each queue family, and whether it can present to `surface` when there is one.
fn queue_families(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    surface: Option<&WindowSurface>,
) -> Result<Vec<QueueFamily>, VulkanError> {
    // SAFETY: `physical` came from this instance's enumeration.
    let properties = unsafe {
        instance
            .instance
            .get_physical_device_queue_family_properties(physical)
    };
    let _shared = surface.map(WindowSurface::shared);
    let mut families = Vec::with_capacity(properties.len());
    for (index, family) in (0_u32..).zip(&properties) {
        let can_present = match surface {
            // SAFETY: `new` checked that the surface is from this instance,
            // and no call has it to itself.
            Some(surface) => unsafe {
                instance.surface_fn.get_physical_device_surface_support(
                    physical,
                    index,
                    surface.raw(),
                )
            }
            .during("vkGetPhysicalDeviceSurfaceSupportKHR")?,
            None => false,
        };
        families.push(QueueFamily {
            flags: family.queue_flags,
            count: family.queue_count,
            can_present,
        });
    }
    Ok(families)
}

fn open(
    instance: &Arc<InstanceShared>,
    physical_device: vk::PhysicalDevice,
    name: String,
    support: DeviceSupport,
    validated: ValidatedRequest,
) -> Result<Arc<DeviceShared>, VulkanError> {
    let enabled = &validated.extensions.enabled;
    let extension_versions =
        ExtensionVersions::query(&instance.instance, physical_device, enabled)?;
    let device = create_logical_device(instance, physical_device, &validated)?;
    let queues = get_queues(&device, &validated.queues);
    let extension_fns = ExtensionFns::load(instance, &device, &validated.extensions.enabled);
    let properties = properties(instance, physical_device);
    let features_on = ResolvedFeatures::of(&validated.features);
    Ok(Arc::new(DeviceShared {
        instance: instance.clone(),
        physical_device,
        device,
        queues,
        extension_fns,
        enabled: validated,
        features_on,
        extension_versions,
        support,
        workarounds: Workarounds::for_vendor(properties.vendor_id),
        properties,
        max_buffer_size: max_buffer_size(instance, physical_device),
        timelines: TimelineRegistry::default(),
        samplers: LiveSamplers::default(),
        sparse_space: SparseSpace::default(),
        lost: AtomicBool::new(false),
        loss_confirmed: AtomicBool::new(false),
        name,
    }))
}

fn create_logical_device(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
    validated: &ValidatedRequest,
) -> Result<ash::Device, VulkanError> {
    let counts = validated.queues.queue_counts();
    let most = counts.iter().map(|&(_, count)| count).max().unwrap_or(1);
    let priorities = alloc::vec![1.0_f32; most as usize];
    let queue_infos: Vec<_> = counts
        .iter()
        .map(|&(family, count)| {
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&priorities[..count as usize])
        })
        .collect();
    let extensions: Vec<*const c_char> = validated
        .extensions
        .enabled
        .iter()
        .map(|name| name.as_ptr())
        .collect();
    let mut chain = RawFeatureChain::new(validated.features.structs());
    let mut features = vk::PhysicalDeviceFeatures2 {
        features: validated.features.core(),
        p_next: chain.head(),
        ..Default::default()
    };
    let create_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_extension_names(&extensions)
        .push_next(&mut features);
    // SAFETY: `evaluate` checked every extension, feature and queue against
    // this device; all pointers refer to locals that outlive the call.
    unsafe {
        instance
            .instance
            .create_device(physical, &create_info, None)
    }
    .during("vkCreateDevice")
}

fn get_queues(device: &ash::Device, assignment: &QueueAssignment) -> Vec<Queue> {
    assignment
        .slots()
        .into_iter()
        .map(|slot| {
            // SAFETY: the device was created with `queue_counts`, which covers
            // every assigned slot.
            let raw = unsafe { device.get_device_queue(slot.family, slot.index) };
            Queue::new(slot, raw)
        })
        .collect()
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

/// `physical`'s `maxBufferSize`.
fn max_buffer_size(instance: &InstanceShared, physical: vk::PhysicalDevice) -> u64 {
    let mut vulkan13 = vk::PhysicalDeviceVulkan13Properties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut vulkan13);
    // SAFETY: `physical` came from this instance's enumeration, and an opened
    // device has at least Vulkan 1.3.
    unsafe {
        instance
            .instance
            .get_physical_device_properties2(physical, &mut properties);
    }
    vulkan13.max_buffer_size
}

fn properties(
    instance: &InstanceShared,
    physical: vk::PhysicalDevice,
) -> vk::PhysicalDeviceProperties {
    // SAFETY: `physical` came from this instance's enumeration.
    unsafe { instance.instance.get_physical_device_properties(physical) }
}
