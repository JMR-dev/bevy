//! The logical device: its queues, enabled extensions and features.

#[cfg(test)]
mod capability_tests;
mod extension_fns;
#[expect(unsafe_code, reason = "lists the driver's device extensions")]
mod extension_versions;
#[cfg(test)]
mod lookup_tests;
mod maintain;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits work to release")]
mod maintain_tests;
#[expect(unsafe_code, reason = "queries sample locations and mixed samples")]
mod multisample;
#[expect(unsafe_code, reason = "queries physical devices and opens one")]
mod open;
#[expect(unsafe_code, reason = "queries the physical device's properties")]
mod properties;
mod queue;
#[cfg(test)]
#[expect(unsafe_code, reason = "passes other devices' objects to be refused")]
mod same_device_tests;
mod workarounds;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, Ordering};

use ash::vk;
use tracing::error;

pub use self::extension_fns::ExtensionFns;
pub(crate) use self::multisample::is_one_sample_count;
pub use self::multisample::{mixed_samples, sample_location_grid, MixedSamples};
pub use self::open::ADAPTER_NAME_ENV;
#[cfg(unix)]
pub(crate) use self::properties::driver_properties;
pub(crate) use self::properties::{extension_properties, vulkan_1_1_properties};
pub use self::queue::{Queue, QueueGuard};
pub use self::workarounds::{barrier_source_stage, fill_ranges, Workarounds};
use crate::capabilities::capability::{Capability, Feature, ResolvedFeatures};
use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::query::DeviceSupport;
use crate::debug_names::with_c_name;
use crate::device_request::ValidatedRequest;
use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;
use crate::queue_selection::QueueRole;
use crate::sampler::LiveSamplers;
use crate::sparse::SparseSpace;
use crate::surface::WindowSurface;

/// Owns the logical device and its queues.
pub struct DeviceShared {
    pub(crate) instance: Arc<InstanceShared>,
    pub(crate) physical_device: vk::PhysicalDevice,
    pub(crate) device: ash::Device,
    /// In ascending slot order, the order to lock several in.
    queues: Vec<Queue>,
    pub(crate) extension_fns: ExtensionFns,
    enabled: ValidatedRequest,
    /// The enabled features again, for [`Self::has`] to answer from while
    /// commands are recorded.
    features_on: ResolvedFeatures,
    extension_versions: extension_versions::ExtensionVersions,
    support: DeviceSupport,
    workarounds: Workarounds,
    /// Core properties, read once at open.
    properties: vk::PhysicalDeviceProperties,
    /// `maxBufferSize`, read once at open.
    max_buffer_size: u64,
    /// Every queue timeline made for this device, for [`Self::maintain`].
    timelines: maintain::TimelineRegistry,
    /// How many samplers exist, which the device limits.
    pub(crate) samplers: LiveSamplers,
    /// How much address space sparse resources take up, which is limited too.
    pub(crate) sparse_space: SparseSpace,
    /// Set once a call reports `VK_ERROR_DEVICE_LOST`, or a caller says so.
    lost: AtomicBool,
    /// Set once one of this crate's own calls reports it.
    loss_confirmed: AtomicBool,
    /// Device name, for logs.
    pub name: String,
}

impl DeviceShared {
    /// The ash device, for calls this crate doesn't wrap yet.
    pub fn raw(&self) -> &ash::Device {
        &self.device
    }

    /// Fails with `refusal` unless `object_device`, the device an object was
    /// made on, is this one: Vulkan forbids mixing devices' objects.
    pub(crate) fn require_same<E>(&self, object_device: &Self, refusal: E) -> Result<(), E> {
        if core::ptr::eq(self, object_device) {
            Ok(())
        } else {
            Err(refusal)
        }
    }

    /// Whether a call has reported `VK_ERROR_DEVICE_LOST`.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Whether one of this crate's own calls has reported
    /// `VK_ERROR_DEVICE_LOST`, so that the driver may be asked about it.
    pub(crate) fn is_loss_confirmed(&self) -> bool {
        self.loss_confirmed.load(Ordering::Acquire)
    }

    /// Passes `error` through, marking the device lost if it says so.
    ///
    /// This crate's own calls already do this. Pass the errors of calls
    /// made through [`Self::raw`] here, so that [`Self::is_lost`] sees them.
    /// The driver's fault report and checkpoints stay out of reach until one
    /// of this crate's calls, such as [`Self::wait_idle`], reports the loss
    /// too, since Vulkan allows asking for them only on a lost device.
    pub fn note_error(&self, error: VulkanError) -> VulkanError {
        if crate::diagnostics::is_device_lost(&error) && !self.lost.swap(true, Ordering::AcqRel) {
            error!("{}: device lost: {error}", self.name);
        }
        error
    }

    /// [`Self::note_error`] for the error of a call this crate made. The
    /// first loss logs the device's fault report, when it has one.
    pub(crate) fn note_own_error(&self, error: VulkanError) -> VulkanError {
        let error = self.note_error(error);
        let first_loss = crate::diagnostics::is_device_lost(&error)
            && !self.loss_confirmed.swap(true, Ordering::AcqRel);
        if first_loss {
            match crate::diagnostics::fault_report(self) {
                Ok(report) => error!("{}: fault report: {report:?}", self.name),
                Err(reason) => error!("{}: no fault report: {reason}", self.name),
            }
        }
        error
    }

    /// Like [`VkResultExt::during`], also passing the error through
    /// [`Self::note_own_error`].
    pub(crate) fn noted<T>(
        &self,
        result: Result<T, vk::Result>,
        call: &'static str,
    ) -> Result<T, VulkanError> {
        result
            .during(call)
            .map_err(|error| self.note_own_error(error))
    }

    /// What the physical device offers: API version, extensions and features.
    pub fn support(&self) -> &DeviceSupport {
        &self.support
    }

    /// The device extensions that were enabled, dependencies included.
    pub fn enabled_extensions(&self) -> &[&'static CStr] {
        &self.enabled.extensions.enabled
    }

    /// The driver's version of `extension`, or 0 when it isn't enabled or
    /// only a layer provides it.
    pub(crate) fn extension_version(&self, extension: &CStr) -> u32 {
        self.extension_versions.get(extension)
    }

    /// The features that were enabled, the baseline included.
    pub fn enabled_features(&self) -> &FeatureSet {
        &self.enabled.features
    }

    /// Whether the device was opened with `capability`: a feature that was
    /// enabled, or a device extension.
    pub(crate) fn has(&self, capability: impl Into<Capability>) -> bool {
        match capability.into() {
            Capability::Feature(feature) => self.features_on.has(feature),
            Capability::Extension(name) => self.enabled_extensions().contains(&name),
        }
    }

    /// The physical device this device was opened on.
    pub fn physical_device(&self) -> vk::PhysicalDevice {
        self.physical_device
    }

    /// What queues of `family` can do; empty for a family the device
    /// doesn't have.
    #[expect(unsafe_code, reason = "queries the queue families")]
    pub fn queue_family_flags(&self, family: u32) -> vk::QueueFlags {
        // SAFETY: the physical device belongs to this instance.
        let families = unsafe {
            self.instance
                .instance
                .get_physical_device_queue_family_properties(self.physical_device)
        };
        let index = usize::try_from(family).unwrap_or(usize::MAX);
        families
            .get(index)
            .map_or(vk::QueueFlags::empty(), |properties| properties.queue_flags)
    }

    /// The device's core properties.
    pub fn properties(&self) -> &vk::PhysicalDeviceProperties {
        &self.properties
    }

    /// The device's core limits.
    pub fn limits(&self) -> &vk::PhysicalDeviceLimits {
        &self.properties.limits
    }

    /// The most bytes a buffer can hold.
    pub(crate) fn max_buffer_size(&self) -> u64 {
        self.max_buffer_size
    }

    /// `VK_KHR_maintenance5`'s functions, when it and its feature are on.
    pub(crate) fn maintenance5(&self) -> Option<&ash::khr::maintenance5::Device> {
        let feature = self.has(Feature::MAINTENANCE5);
        self.extension_fns.maintenance5.as_ref().filter(|_| feature)
    }

    /// `VK_KHR_maintenance6`'s functions, when it and its feature are on.
    pub(crate) fn maintenance6(&self) -> Option<&ash::khr::maintenance6::Device> {
        let feature = self.has(Feature::MAINTENANCE6);
        self.extension_fns.maintenance6.as_ref().filter(|_| feature)
    }

    /// `VK_EXT_descriptor_buffer`'s functions, when it and its
    /// `descriptorBuffer` feature are on.
    pub(crate) fn descriptor_buffer(&self) -> Option<&ash::ext::descriptor_buffer::Device> {
        let feature = self.has(Feature::DESCRIPTOR_BUFFER);
        self.extension_fns
            .descriptor_buffer
            .as_ref()
            .filter(|_| feature)
    }

    /// The queue serving `role`, if the request asked for that role.
    pub fn queue(&self, role: QueueRole) -> Option<&Queue> {
        let slot = self.enabled.queues.slot(role)?;
        self.queues.iter().find(|queue| queue.slot() == slot)
    }

    /// The graphics queue, which presents on presenting devices.
    pub fn graphics_queue(&self) -> &Queue {
        self.queue(QueueRole::Graphics)
            .expect("every device request includes the graphics role")
    }

    /// Waits until the GPU is idle, holding every queue's lock as
    /// `vkDeviceWaitIdle` requires.
    #[expect(unsafe_code, reason = "waits for the device")]
    pub fn wait_idle(&self) -> Result<(), VulkanError> {
        let locks: Vec<QueueGuard<'_>> = self.queues.iter().map(Queue::lock).collect();
        // SAFETY: every queue of the device is locked, as the call requires.
        let idle = unsafe { self.device.device_wait_idle() };
        drop(locks);
        self.noted(idle, "vkDeviceWaitIdle")
    }

    /// The swapchain functions, or an error on a headless device.
    pub(crate) fn swapchain_fn(&self) -> Result<&ash::khr::swapchain::Device, VulkanError> {
        self.extension_fns
            .swapchain
            .as_ref()
            .ok_or(VulkanError::Call {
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
    #[expect(unsafe_code, reason = "names a handle the caller vouches for")]
    pub unsafe fn set_object_name<H: vk::Handle>(
        &self,
        object: H,
        name: &str,
    ) -> Result<(), VulkanError> {
        let Some(debug_utils) = &self.extension_fns.debug_utils else {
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

    /// Fails when the graphics queue can't present to `surface`, as can happen for
    /// a second window on another display, or when it is from another instance.
    #[expect(unsafe_code, reason = "queries surface support")]
    pub fn ensure_can_present_to(&self, surface: &WindowSurface) -> Result<(), VulkanError> {
        surface.check_instance(&self.instance)?;
        let _shared = surface.shared();
        // SAFETY: the surface and this device's physical device share one
        // instance, and no call has the surface to itself.
        let supported = unsafe {
            self.instance
                .surface_fn
                .get_physical_device_surface_support(
                    self.physical_device,
                    self.graphics_queue().slot().family,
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

#[expect(unsafe_code, reason = "destroys the device")]
impl Drop for DeviceShared {
    fn drop(&mut self) {
        if !self.is_done_with("a device") {
            // Vulkan wants the instance destroyed after its devices.
            core::mem::forget(self.instance.clone());
            return;
        }
        // SAFETY: every child object holds an `Arc` to this device, so none remain,
        // and the GPU has finished with them.
        unsafe { self.device.destroy_device(None) };
    }
}

#[cfg(test)]
mod tests;
