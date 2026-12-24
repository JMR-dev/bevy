//! Acquiring and presenting swapchain images, releasing images without
//! presenting them, and HDR metadata.

use ash::vk;

use super::{
    Acquire, AcquiredImage, PresentOptions, Swapchain, SwapchainError, ACQUIRE_TIMEOUT_NS,
};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::non_empty::non_empty;

impl Swapchain {
    /// Acquires the next image, signaling `image_available` when it is
    /// ready for rendering. Only [`Acquire::Ready`] signals it, and an error
    /// may have: after one, use neither the semaphore nor this swapchain for
    /// another acquire.
    ///
    /// # Safety
    ///
    /// `image_available` must be a binary semaphore of this device that is
    /// unsignaled, with no signal or wait on it still pending. Once an image
    /// is ready, it must stay alive until work that waits on it finishes.
    pub unsafe fn acquire(
        &mut self,
        image_available: vk::Semaphore,
    ) -> Result<Acquire, VulkanError> {
        self.check_current()?;
        // SAFETY: the swapchain is live and not retired, and the caller
        // vouches for the semaphore.
        let result = unsafe {
            self.swapchain_fn.acquire_next_image(
                self.handle,
                ACQUIRE_TIMEOUT_NS,
                image_available,
                vk::Fence::null(),
            )
        };
        let (index, suboptimal) = match result {
            Ok(acquired) => acquired,
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => return Ok(Acquire::NotReady),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Ok(Acquire::OutOfDate),
            Err(result) => return self.device.noted(Err(result), "vkAcquireNextImageKHR"),
        };
        self.acquired.acquire(index)?;
        Ok(Acquire::Ready {
            image: self.acquired_image(index)?,
            suboptimal,
        })
    }

    /// What the caller gets of image `index`, just acquired.
    fn acquired_image(&mut self, index: u32) -> Result<AcquiredImage, VulkanError> {
        let slot = index as usize;
        Ok(AcquiredImage {
            index,
            image: self.images[slot],
            view: self.view(slot)?,
            render_finished: self.render_finished[slot],
        })
    }

    /// Presents `image`. Returns `true` when the swapchain should be rebuilt.
    ///
    /// # Safety
    ///
    /// As for [`Self::present_with`].
    pub unsafe fn present(&mut self, image: &AcquiredImage) -> Result<bool, VulkanError> {
        // SAFETY: upheld by the caller.
        unsafe { self.present_with(image, &PresentOptions::default()) }
    }

    /// Presents `image` with `options`. Returns `true` when the swapchain
    /// should be rebuilt.
    ///
    /// With `swapchainMaintenance1`, it first waits, for a bounded time, for
    /// the image's last present to finish. If that times out, or the image's
    /// fence can't be reset, the image is still acquired and can be
    /// presented again.
    ///
    /// # Safety
    ///
    /// - `image` must come from this swapchain's last acquire of that image.
    /// - Work submitted after that acquire must signal the image's
    ///   `render_finished` once, along with every signal the work depends on,
    ///   and leave the image in `PRESENT_SRC_KHR`. Without a signal the
    ///   present may block forever, with the graphics queue locked.
    /// - That signal must not be submitted before the acquire returns: until
    ///   the image is acquired again, its last present may still be waiting
    ///   on the semaphore. The wait above doesn't cover this, since it comes
    ///   after the signal.
    pub unsafe fn present_with(
        &mut self,
        image: &AcquiredImage,
        options: &PresentOptions<'_>,
    ) -> Result<bool, VulkanError> {
        self.check_options(options)?;
        if let Some(id) = options.id {
            self.present_ids.check_next(id)?;
        }
        self.wait_for_last_present(image.index)?;
        let fence = self.present_fences.get(image.index as usize).copied();
        let fence = self
            .acquired
            .present(image.index, || reset_present_fence(&self.device, fence))?;
        let wait = [self.render_finished[image.index as usize]];
        let swapchains = [self.handle];
        let indices = [image.index];
        let fences = [fence];
        let modes = [options.mode.unwrap_or_default()];
        let present_ids = [options.id.unwrap_or(0)];
        let regions = [present_region(options.changed)];
        let mut fence_info = vk::SwapchainPresentFenceInfoEXT::default().fences(&fences);
        let mut mode_info = vk::SwapchainPresentModeInfoEXT::default().present_modes(&modes);
        let mut id_info = vk::PresentIdKHR::default().present_ids(&present_ids);
        let mut region_info = vk::PresentRegionsKHR::default().regions(&regions);
        let mut present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        if fence != vk::Fence::null() {
            present_info = present_info.push_next(&mut fence_info);
        }
        if options.mode.is_some() {
            present_info = present_info.push_next(&mut mode_info);
        }
        if options.id.is_some() {
            present_info = present_info.push_next(&mut id_info);
        }
        if options.changed.is_some() {
            present_info = present_info.push_next(&mut region_info);
        }
        let queue = self.device.graphics_queue().lock();
        // SAFETY: the image was acquired from this swapchain and not yet given
        // back, the caller submitted the work that signals `render_finished`
        // and prepares the image, the fence is unsignaled, the options were
        // checked, and the queue is locked.
        let result = unsafe { self.swapchain_fn.queue_present(*queue, &present_info) };
        drop(queue);
        if let Some(id) = options.id {
            self.present_ids.record(id);
        }
        match result {
            Ok(suboptimal) => Ok(suboptimal),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(true),
            Err(result) => self.device.noted(Err(result), "vkQueuePresentKHR"),
        }
    }

    /// Gives acquired images back without presenting them, as before a
    /// rebuild. Needs `swapchainMaintenance1`.
    ///
    /// # Safety
    ///
    /// No pending work uses the images, and each one's acquire semaphore
    /// has been waited on.
    pub unsafe fn release_images(&mut self, indices: &[u32]) -> Result<(), VulkanError> {
        let release = self
            .device
            .extension_fns
            .swapchain_maintenance1
            .as_ref()
            .filter(|_| !self.present_fences.is_empty())
            .ok_or(SwapchainError::FeatureNotEnabled("swapchainMaintenance1"))?;
        self.acquired.release(indices)?;
        let info = vk::ReleaseSwapchainImagesInfoEXT::default()
            .swapchain(self.handle)
            .image_indices(indices);
        // SAFETY: every image is acquired and not presented, and the caller
        // vouches no work uses them.
        unsafe { release.release_swapchain_images(&info) }.during("vkReleaseSwapchainImagesEXT")
    }

    /// Tells the display how the images' HDR content was mastered. Needs
    /// `VK_EXT_hdr_metadata`. Structs chained to `metadata` are ignored.
    pub fn set_hdr_metadata(
        &mut self,
        metadata: &vk::HdrMetadataEXT<'_>,
    ) -> Result<(), VulkanError> {
        let hdr = self
            .device
            .extension_fns
            .hdr_metadata
            .as_ref()
            .ok_or(SwapchainError::NeedsExtension("VK_EXT_hdr_metadata"))?;
        // Safe code can set these two to anything, and the driver follows the
        // pointer.
        let metadata = vk::HdrMetadataEXT {
            s_type: vk::StructureType::HDR_METADATA_EXT,
            p_next: core::ptr::null(),
            ..*metadata
        };
        // SAFETY: the swapchain is live and the extension enabled, and the
        // metadata points at nothing.
        unsafe { hdr.set_hdr_metadata(&[self.handle], &[metadata]) };
        Ok(())
    }

    /// With present fences, waits until image `index`'s last present has
    /// signaled its fence, bounded.
    fn wait_for_last_present(&self, index: u32) -> Result<(), VulkanError> {
        let Some(&fence) = self.present_fences.get(index as usize) else {
            return Ok(());
        };
        // SAFETY: the fence belongs to this device.
        let result = unsafe {
            self.device
                .device
                .wait_for_fences(&[fence], true, ACQUIRE_TIMEOUT_NS)
        };
        self.device.noted(result, "vkWaitForFences (present fence)")
    }
}

/// `fence`, which an image's next present signals, reset, or null without
/// present fences. Call [`Swapchain::wait_for_last_present`] first.
fn reset_present_fence(
    device: &DeviceShared,
    fence: Option<vk::Fence>,
) -> Result<vk::Fence, VulkanError> {
    let Some(fence) = fence else {
        return Ok(vk::Fence::null());
    };
    // SAFETY: `present_with` just waited for the fence, so no present still
    // signals it.
    unsafe { device.device.reset_fences(&[fence]) }.during("vkResetFences")?;
    Ok(fence)
}

/// The changed region of a present, from `changed`; `None` or no
/// rectangles means the whole image changed.
fn present_region(changed: Option<&[vk::RectLayerKHR]>) -> vk::PresentRegionKHR<'_> {
    let region = vk::PresentRegionKHR::default();
    match changed.and_then(non_empty) {
        Some(rectangles) => region.rectangles(rectangles),
        None => region,
    }
}
