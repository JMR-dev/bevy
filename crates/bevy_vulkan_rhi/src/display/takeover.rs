//! Finding a display by its DRM connector or `RandR` output, and taking it
//! over from the window system for direct presentation.

use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;

use super::fns::needs;
use super::query::Displays;
use crate::error::{VkResultExt, VulkanError};

impl Displays {
    /// The display on DRM connector `connector_id` of the card `drm` is
    /// open on, or `None` if this GPU drives no display there.
    #[cfg(unix)]
    pub fn drm_display(
        &self,
        drm: std::os::fd::BorrowedFd<'_>,
        connector_id: u32,
    ) -> Result<Option<vk::DisplayKHR>, VulkanError> {
        use std::os::fd::AsRawFd;
        let fns = needs(self.fns.drm.as_ref(), "VK_EXT_acquire_drm_display")?;
        // SAFETY: `drm` is an open file descriptor for the call's length.
        let display =
            unsafe { fns.get_drm_display(self.physical(), drm.as_raw_fd(), connector_id) }
                .during("vkGetDrmDisplayEXT")?;
        Ok(non_null(display))
    }

    /// Takes `display` over through `drm`, which must be the DRM master of
    /// the card, until [`Self::release_display`].
    #[cfg(unix)]
    pub fn acquire_drm_display(
        &self,
        drm: std::os::fd::BorrowedFd<'_>,
        display: vk::DisplayKHR,
    ) -> Result<(), VulkanError> {
        use std::os::fd::AsRawFd;
        let fns = needs(self.fns.drm.as_ref(), "VK_EXT_acquire_drm_display")?;
        self.check_display(display)?;
        // SAFETY: `drm` is open for the call's length; `display` belongs to
        // this physical device.
        unsafe { fns.acquire_drm_display(self.physical(), drm.as_raw_fd(), display) }
            .during("vkAcquireDrmDisplayEXT")
    }

    /// The display on `RandR` output `output` of the X server `xlib` is
    /// connected to, or `None` if this GPU drives no display there.
    ///
    /// # Safety
    ///
    /// `xlib` must be an open Xlib `Display` connection.
    pub unsafe fn randr_output_display(
        &self,
        xlib: NonNull<c_void>,
        output: vk::RROutput,
    ) -> Result<Option<vk::DisplayKHR>, VulkanError> {
        let fns = needs(self.fns.xlib.as_ref(), "VK_EXT_acquire_xlib_display")?;
        let mut display = vk::DisplayKHR::null();
        // SAFETY: the caller keeps `xlib` open.
        unsafe {
            (fns.fp().get_rand_r_output_display_ext)(
                self.physical(),
                xlib.as_ptr(),
                output,
                &raw mut display,
            )
        }
        .result()
        .during("vkGetRandROutputDisplayEXT")?;
        Ok(non_null(display))
    }

    /// Takes `display` over from the X server, until
    /// [`Self::release_display`].
    ///
    /// # Safety
    ///
    /// `xlib` must be an open Xlib `Display` connection.
    pub unsafe fn acquire_xlib_display(
        &self,
        xlib: NonNull<c_void>,
        display: vk::DisplayKHR,
    ) -> Result<(), VulkanError> {
        let fns = needs(self.fns.xlib.as_ref(), "VK_EXT_acquire_xlib_display")?;
        self.check_display(display)?;
        // SAFETY: the caller keeps `xlib` open; `display` belongs to this
        // physical device.
        unsafe { (fns.fp().acquire_xlib_display_ext)(self.physical(), xlib.as_ptr(), display) }
            .result()
            .during("vkAcquireXlibDisplayEXT")
    }

    /// Gives a display taken over back to the window system.
    pub fn release_display(&self, display: vk::DisplayKHR) -> Result<(), VulkanError> {
        let fns = needs(self.fns.direct_mode.as_ref(), "VK_EXT_direct_mode_display")?;
        self.check_display(display)?;
        // SAFETY: `display` belongs to this physical device.
        unsafe { (fns.fp().release_display_ext)(self.physical(), display) }
            .result()
            .during("vkReleaseDisplayEXT")
    }
}

fn non_null(display: vk::DisplayKHR) -> Option<vk::DisplayKHR> {
    (display != vk::DisplayKHR::null()).then_some(display)
}
