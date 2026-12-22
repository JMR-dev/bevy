//! Present IDs and waits, incremental present, and NVIDIA low latency
//! mode (`VK_NV_low_latency2`).

use alloc::vec::Vec;
use std::sync::{MutexGuard, PoisonError};

use ash::vk;

use super::timing_rules::{check_regions, PresentIds};
use super::{PresentOptions, Swapchain, SwapchainError};
use crate::error::{VkResultExt, VulkanError};

/// How NVIDIA low latency mode paces frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct LatencySleepMode {
    /// Whether low latency mode is on.
    pub low_latency: bool,
    /// Whether to raise clocks to cut latency further.
    pub boost: bool,
    /// The shortest time between frames, in microseconds; 0 for no limit.
    pub minimum_interval_us: u32,
}

impl Swapchain {
    /// Checks a present's options against the swapchain and device.
    pub(super) fn check_options(&self, options: &PresentOptions<'_>) -> Result<(), VulkanError> {
        if options
            .mode
            .is_some_and(|mode| !self.switchable_modes.contains(&mode))
        {
            return Err(SwapchainError::Invalid(
                "a present switches only to one of the swapchain's switchable modes",
            )
            .into());
        }
        if options.id.is_some() && !self.device.enabled_features().is_on("presentId") {
            return Err(SwapchainError::FeatureNotEnabled("presentId").into());
        }
        if let Some(changed) = options.changed {
            let incremental = ash::khr::incremental_present::NAME;
            if !self.device.enabled_extensions().contains(&incremental) {
                return Err(SwapchainError::NeedsExtension("VK_KHR_incremental_present").into());
            }
            check_regions(changed, self.extent)?;
        }
        Ok(())
    }

    pub(super) fn present_ids(&self) -> MutexGuard<'_, PresentIds> {
        // Updated in single steps, so a panic elsewhere can't leave it half
        // changed.
        self.present_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The last present ID used, or 0 for none.
    pub fn last_present_id(&self) -> u64 {
        self.present_ids().last()
    }

    /// Waits up to `timeout_ns` for the present with `id`, or a later one,
    /// to reach the display. Returns `false` on timeout. Needs
    /// `presentWait`.
    pub fn wait_for_present(&self, id: u64, timeout_ns: u64) -> Result<bool, VulkanError> {
        self.check_current()?;
        let wait = self
            .device
            .extension_fns
            .present_wait
            .as_ref()
            .filter(|_| self.device.enabled_features().is_on("presentWait"))
            .ok_or(SwapchainError::FeatureNotEnabled("presentWait"))?;
        self.present_ids().check_wait(id)?;
        // SAFETY: the swapchain is live and not retired, and a present with
        // `id` was made.
        let result = unsafe { wait.wait_for_present(self.handle, id, timeout_ns) };
        match result {
            Ok(()) => Ok(true),
            Err(vk::Result::TIMEOUT) => Ok(false),
            Err(result) => self.device.noted(Err(result), "vkWaitForPresentKHR"),
        }
    }

    /// Sets how low latency mode paces frames. Needs a swapchain made with
    /// [`super::SwapchainDesc::low_latency`].
    pub fn set_latency_sleep_mode(&self, mode: &LatencySleepMode) -> Result<(), VulkanError> {
        let latency = self.latency_fns()?;
        let info = vk::LatencySleepModeInfoNV::default()
            .low_latency_mode(mode.low_latency)
            .low_latency_boost(mode.boost)
            .minimum_interval_us(mode.minimum_interval_us);
        // SAFETY: the swapchain is live and was made for low latency.
        unsafe { latency.set_latency_sleep_mode(self.handle, Some(&info)) }
            .during("vkSetLatencySleepModeNV")
    }

    /// Asks the driver to signal `semaphore` with `value` when the next
    /// frame should start; the caller waits for it on the host.
    ///
    /// # Safety
    ///
    /// `semaphore` is a timeline semaphore of this device, and `value` is
    /// above its current and every pending value.
    pub unsafe fn latency_sleep(
        &self,
        semaphore: vk::Semaphore,
        value: u64,
    ) -> Result<(), VulkanError> {
        let latency = self.latency_fns()?;
        let info = vk::LatencySleepInfoNV::default()
            .signal_semaphore(semaphore)
            .value(value);
        // SAFETY: the caller vouches for the semaphore and value.
        unsafe { latency.latency_sleep(self.handle, &info) }.during("vkLatencySleepNV")
    }

    /// Marks a point in the frame that will be presented with `present_id`.
    pub fn set_latency_marker(
        &self,
        present_id: u64,
        marker: vk::LatencyMarkerNV,
    ) -> Result<(), VulkanError> {
        let latency = self.latency_fns()?;
        let info = vk::SetLatencyMarkerInfoNV::default()
            .present_id(present_id)
            .marker(marker);
        // SAFETY: the swapchain is live and was made for low latency.
        unsafe { latency.set_latency_marker(self.handle, &info) };
        Ok(())
    }

    /// The driver's timings for recent frames, oldest first.
    pub fn latency_timings(
        &self,
    ) -> Result<Vec<vk::LatencyTimingsFrameReportNV<'static>>, VulkanError> {
        let latency = self.latency_fns()?;
        let mut count_info = vk::GetLatencyMarkerInfoNV::default();
        // SAFETY: a null array asks only for the count.
        unsafe { latency.get_latency_timings(self.handle, &mut count_info) };
        let mut timings = alloc::vec![vk::LatencyTimingsFrameReportNV::default(); count_info.timing_count as usize];
        let mut info = vk::GetLatencyMarkerInfoNV::default().timings(&mut timings);
        // SAFETY: the array holds the count just read.
        unsafe { latency.get_latency_timings(self.handle, &mut info) };
        let filled = info.timing_count as usize;
        timings.truncate(filled);
        Ok(timings)
    }

    /// Tells the driver the graphics queue's work is out of band: it
    /// doesn't feed the frames low latency mode paces.
    pub fn notify_out_of_band(
        &self,
        queue_type: vk::OutOfBandQueueTypeNV,
    ) -> Result<(), VulkanError> {
        let latency = self.latency_fns()?;
        let info = vk::OutOfBandQueueTypeInfoNV::default().queue_type(queue_type);
        let queue = self.device.graphics_queue().lock();
        // SAFETY: the queue is locked, and the extension enabled.
        unsafe { latency.queue_notify_out_of_band(*queue, &info) };
        Ok(())
    }

    fn latency_fns(&self) -> Result<&ash::nv::low_latency2::Device, SwapchainError> {
        let latency = self
            .device
            .extension_fns
            .low_latency2
            .as_ref()
            .ok_or(SwapchainError::NeedsExtension("VK_NV_low_latency2"))?;
        if self.low_latency {
            Ok(latency)
        } else {
            Err(SwapchainError::Invalid(
                "low latency calls need a swapchain made with low_latency",
            ))
        }
    }
}
