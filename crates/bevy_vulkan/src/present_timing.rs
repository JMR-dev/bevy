//! Opt-in present timing: present IDs, pacing on present waits, changed
//! regions, and NVIDIA low latency mode. Set [`PRESENT_TIMING_ENV`] to `1`.

use alloc::sync::Arc;

use ash::vk;
use bevy_ecs::prelude::*;
use bevy_log::{info, warn};

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::{VkResultExt, VulkanError};
use bevy_vulkan_rhi::frame::FRAMES_IN_FLIGHT;
use bevy_vulkan_rhi::swapchain::{
    LatencySleepMode, PresentOptions, PresentWait, Swapchain, SwapchainError,
};

/// Set to `1` to turn present timing on.
pub const PRESENT_TIMING_ENV: &str = "BEVY_VULKAN_PRESENT_TIMING";

/// How long to wait for a present or a latency sleep before going on.
const WAIT_TIMEOUT_NS: u64 = 100_000_000;

/// Whether present timing was asked for, read once at startup.
#[derive(Resource, Clone, Copy, Default)]
pub struct PresentTimingRequested(pub bool);

impl PresentTimingRequested {
    /// Reads [`PRESENT_TIMING_ENV`].
    pub fn from_env() -> Self {
        Self(std::env::var(PRESENT_TIMING_ENV).is_ok_and(|value| value == "1"))
    }
}

/// Whether swapchains on `device` should be made for low latency mode.
pub fn low_latency_enabled(device: &DeviceShared) -> bool {
    device
        .enabled_extensions()
        .contains(&ash::nv::low_latency2::NAME)
}

/// A window's present timing state, and what it saw.
pub struct PresentTiming {
    device: Arc<DeviceShared>,
    /// Signaled by the driver when low latency mode says to start a frame.
    sleep_semaphore: Option<vk::Semaphore>,
    sleep_value: u64,
    waits: u64,
    wait_timeouts: u64,
}

impl PresentTiming {
    /// Present timing for a window on `device`, or `None` when the device
    /// has none.
    pub fn new(device: &Arc<DeviceShared>) -> Result<Option<Self>, VulkanError> {
        if !device.enabled_features().is_on("presentWait") {
            return Ok(None);
        }
        let sleep_semaphore = if low_latency_enabled(device) {
            Some(timeline_semaphore(device)?)
        } else {
            None
        };
        Ok(Some(Self::with_semaphore(device.clone(), sleep_semaphore)))
    }

    /// Present timing with low latency mode if there is a semaphore for it.
    pub(crate) fn with_semaphore(
        device: Arc<DeviceShared>,
        sleep_semaphore: Option<vk::Semaphore>,
    ) -> Self {
        Self {
            device,
            sleep_semaphore,
            sleep_value: 0,
            waits: 0,
            wait_timeouts: 0,
        }
    }

    /// Turns low latency mode on for a freshly built swapchain.
    pub fn configure(&self, swapchain: &Swapchain) -> Result<(), VulkanError> {
        if self.sleep_semaphore.is_none() {
            return Ok(());
        }
        let mode = LatencySleepMode {
            low_latency: true,
            ..LatencySleepMode::default()
        };
        swapchain.set_latency_sleep_mode(&mode)
    }

    /// Before a frame: sleeps as low latency mode asks, then waits for the
    /// present [`FRAMES_IN_FLIGHT`] frames back. Returns the ID this
    /// frame's present takes. Refuses another device's swapchain.
    pub fn begin_frame(&mut self, swapchain: &mut Swapchain) -> Result<u64, VulkanError> {
        if !Arc::ptr_eq(&self.device, swapchain.device()) {
            let refusal = "the swapchain is from another device";
            return Err(SwapchainError::Invalid(refusal).into());
        }
        let id = swapchain.last_present_id() + 1;
        self.sleep(swapchain)?;
        self.mark(swapchain, id, vk::LatencyMarkerNV::SIMULATION_START)?;
        let behind = id.saturating_sub(FRAMES_IN_FLIGHT as u64);
        if behind > 0 {
            self.waits += 1;
            match swapchain.wait_for_present(behind, WAIT_TIMEOUT_NS)? {
                PresentWait::TimedOut => self.wait_timeouts += 1,
                // The frame's acquire or present asks for the rebuild.
                PresentWait::Shown | PresentWait::OutOfDate => {}
            }
        }
        Ok(id)
    }

    /// Presents `image` as present `id`, marking the whole image changed.
    ///
    /// # Safety
    /// As for [`Swapchain::present_with`].
    pub unsafe fn present(
        &self,
        swapchain: &mut Swapchain,
        image: &bevy_vulkan_rhi::swapchain::AcquiredImage,
        id: u64,
    ) -> Result<bool, VulkanError> {
        let whole = [vk::RectLayerKHR {
            offset: vk::Offset2D::default(),
            extent: swapchain.extent(),
            layer: 0,
        }];
        let options = PresentOptions {
            id: Some(id),
            changed: Some(&whole),
            ..PresentOptions::default()
        };
        self.mark(swapchain, id, vk::LatencyMarkerNV::PRESENT_START)?;
        // SAFETY: upheld by the caller.
        let rebuild = unsafe { swapchain.present_with(image, &options) }?;
        self.mark(swapchain, id, vk::LatencyMarkerNV::PRESENT_END)?;
        Ok(rebuild)
    }

    /// Marks `marker` for present `id` in low latency mode.
    pub fn mark(
        &self,
        swapchain: &Swapchain,
        id: u64,
        marker: vk::LatencyMarkerNV,
    ) -> Result<(), VulkanError> {
        if self.sleep_semaphore.is_some() {
            swapchain.set_latency_marker(id, marker)?;
        }
        Ok(())
    }

    /// Logs what the driver reports for recent frames, before a swapchain
    /// is retired.
    pub fn report(&self, swapchain: &Swapchain) {
        if self.sleep_semaphore.is_none() {
            return;
        }
        match swapchain.latency_timings() {
            Ok(timings) => info!("Low latency timings for {} frame(s)", timings.len()),
            Err(error) => warn!("Low latency timings: {error}"),
        }
    }

    fn sleep(&mut self, swapchain: &Swapchain) -> Result<(), VulkanError> {
        let Some(semaphore) = self.sleep_semaphore else {
            return Ok(());
        };
        self.sleep_value += 1;
        // SAFETY: the semaphore is this window's own timeline, and each
        // value is above the last.
        unsafe { swapchain.latency_sleep(semaphore, self.sleep_value) }?;
        let semaphores = [semaphore];
        let values = [self.sleep_value];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        // SAFETY: the semaphore belongs to this device.
        match unsafe { self.device.raw().wait_semaphores(&info, WAIT_TIMEOUT_NS) } {
            Ok(()) | Err(vk::Result::TIMEOUT) => Ok(()),
            Err(result) => Err(self.device.note_error(VulkanError::Call {
                call: "vkWaitSemaphores (latency sleep)",
                result,
            })),
        }
    }
}

impl Drop for PresentTiming {
    fn drop(&mut self) {
        info!(
            "Present timing: {} present wait(s), {} timed out",
            self.waits, self.wait_timeouts
        );
        let Some(semaphore) = self.sleep_semaphore else {
            return;
        };
        let semaphores = [semaphore];
        let values = [self.sleep_value];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        // SAFETY: the semaphore belongs to this device.
        let waited = unsafe { self.device.raw().wait_semaphores(&info, 1_000_000_000) };
        if sleeps_are_over(&self.device, waited) {
            // SAFETY: the driver no longer touches the semaphore.
            unsafe { self.device.raw().destroy_semaphore(semaphore, None) };
        } else {
            // Vulkan wants the device destroyed after its semaphores.
            core::mem::forget(self.device.clone());
        }
    }
}

/// Whether the driver is done with a window's sleep semaphore, given the
/// result of waiting for its last sleep. Nothing runs on a lost device, but
/// only this wait proves the loss: anyone can report one to the device.
fn sleeps_are_over(device: &DeviceShared, waited: Result<(), vk::Result>) -> bool {
    let lost = waited == Err(vk::Result::ERROR_DEVICE_LOST);
    let Err(error) = waited.during("vkWaitSemaphores (last latency sleep)") else {
        return true;
    };
    let error = device.note_error(error);
    if lost {
        return true;
    }
    // A sleep that never signaled may still; leaking is safer than destroying
    // a semaphore the driver will touch.
    warn!("Latency sleep never signaled ({error}); leaking its semaphore");
    false
}

fn timeline_semaphore(device: &DeviceShared) -> Result<vk::Semaphore, VulkanError> {
    let mut timeline = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(0);
    let info = vk::SemaphoreCreateInfo::default().push_next(&mut timeline);
    // SAFETY: plain object creation on a live device.
    unsafe { device.raw().create_semaphore(&info, None) }.during("vkCreateSemaphore")
}

#[cfg(test)]
mod tests {
    use bevy_vulkan_rhi::device_request::DeviceRequest;
    use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};

    use super::*;
    use crate::test_support::headless_surface;

    #[test]
    #[ignore = "requires a Vulkan 1.3 device that presents headless"]
    fn timing_refuses_another_devices_swapchain() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let log = instance.validation_log().clone();
        let test_name = "timing_refuses_another_devices_swapchain";
        let Some(surface) = headless_surface(test_name, &instance) else {
            return;
        };
        let request = DeviceRequest::default();
        let open = || DeviceShared::new(&instance, &request, Some(&surface)).expect("device");
        let (ours, theirs) = (open(), open());
        let mut swapchain = Swapchain::new(&theirs, &surface, (64, 64), None, None)
            .expect("swapchain")
            .expect("the surface has area");
        // Made by hand, since a driver that presents headless may lack
        // present waits.
        let mut timing = PresentTiming::with_semaphore(ours, None);
        assert!(timing.begin_frame(&mut swapchain).is_err());
        timing.device = theirs.clone();
        assert_eq!(timing.begin_frame(&mut swapchain).unwrap(), 1);

        drop((swapchain, timing, theirs, surface, instance));
        assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn only_a_finished_sleep_or_a_lost_device_frees_the_semaphore() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        assert!(sleeps_are_over(&device, Ok(())));
        for unfinished in [vk::Result::TIMEOUT, vk::Result::ERROR_OUT_OF_HOST_MEMORY] {
            assert!(!sleeps_are_over(&device, Err(unfinished)));
        }
        assert!(!device.is_lost());

        assert!(sleeps_are_over(&device, Err(vk::Result::ERROR_DEVICE_LOST)));
        assert!(device.is_lost());
        // Any caller can report a loss, so that alone proves nothing.
        assert!(!sleeps_are_over(&device, Err(vk::Result::TIMEOUT)));
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn a_leaked_semaphore_keeps_its_device() {
        let instance = InstanceShared::new(InstanceOptions::default()).expect("instance");
        let device = DeviceShared::new(&instance, &DeviceRequest::default(), None).expect("device");
        let semaphore = timeline_semaphore(&device).expect("semaphore");
        let mut timing = PresentTiming::with_semaphore(device.clone(), Some(semaphore));
        drop(timing);
        assert_eq!(
            Arc::strong_count(&device),
            1,
            "nothing leaks after no sleep"
        );

        let semaphore = timeline_semaphore(&device).expect("semaphore");
        timing = PresentTiming::with_semaphore(device.clone(), Some(semaphore));
        // Nothing ever signals this value.
        timing.sleep_value = 1;
        drop(timing);
        assert_eq!(Arc::strong_count(&device), 2);
    }
}
