//! Finding a display by its DRM connector or `RandR` output, and taking it
//! over from the window system for direct presentation.

use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;
#[cfg(unix)]
use tracing::error;

#[cfg(unix)]
use super::cards::driver_closes_cards;
use super::fns::needs;
use super::query::Displays;
#[cfg(unix)]
use crate::device::driver_properties;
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
    ///
    /// The driver uses the file for as long, so it gets a copy of `drm` that
    /// stays open, and may keep the card's DRM master, until then. Dropping
    /// this value doesn't give the display back, though another one of the
    /// same instance still can. Give it back before the instance goes: with
    /// Mesa's drivers, the copy otherwise stays open until the process exits.
    #[cfg(unix)]
    pub fn acquire_drm_display(
        &self,
        drm: std::os::fd::BorrowedFd<'_>,
        display: vk::DisplayKHR,
    ) -> Result<(), VulkanError> {
        use std::os::fd::{AsRawFd, IntoRawFd, RawFd};
        let fns = needs(self.fns.drm.as_ref(), "VK_EXT_acquire_drm_display")?;
        self.check_display(display)?;
        let driver = driver_properties(&self.device);
        let driver_closes = driver.driver_info_as_c_str().is_ok_and(driver_closes_cards);
        let card = drm.try_clone_to_owned().map_err(|error| {
            error!("can't copy the DRM file: {error}");
            VulkanError::Call {
                call: "copying the DRM file",
                result: vk::Result::ERROR_TOO_MANY_OBJECTS,
            }
        })?;
        let _shared = self.device.instance.shared_displays();
        let mut held = self.device.instance.held_cards();
        // SAFETY: `card` is open, and stays open until the display is given
        // back; `display` belongs to this physical device, and no call has
        // it to itself.
        unsafe { fns.acquire_drm_display(self.physical(), card.as_raw_fd(), display) }
            .during("vkAcquireDrmDisplayEXT")?;
        if driver_closes {
            // The descriptor now belongs to the driver.
            let _taken: RawFd = card.into_raw_fd();
        } else {
            held.hold((self.physical(), display), card);
        }
        Ok(())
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
    /// `xlib` must be an open Xlib `Display` connection, and stay open
    /// until [`Self::release_display`] gives `display` back or the
    /// instance is destroyed. Dropping this value does neither.
    pub unsafe fn acquire_xlib_display(
        &self,
        xlib: NonNull<c_void>,
        display: vk::DisplayKHR,
    ) -> Result<(), VulkanError> {
        let fns = needs(self.fns.xlib.as_ref(), "VK_EXT_acquire_xlib_display")?;
        self.check_display(display)?;
        let _shared = self.device.instance.shared_displays();
        // SAFETY: the caller keeps `xlib` open; `display` belongs to this
        // physical device, and no call has it to itself.
        unsafe { (fns.fp().acquire_xlib_display_ext)(self.physical(), xlib.as_ptr(), display) }
            .result()
            .during("vkAcquireXlibDisplayEXT")
    }

    /// Gives a display taken over back to the window system.
    pub fn release_display(&self, display: vk::DisplayKHR) -> Result<(), VulkanError> {
        let fns = needs(self.fns.direct_mode.as_ref(), "VK_EXT_direct_mode_display")?;
        self.check_display(display)?;
        let _shared = self.device.instance.shared_displays();
        #[cfg(unix)]
        let mut held = self.device.instance.held_cards();
        // SAFETY: `display` belongs to this physical device, and no call has
        // it to itself.
        unsafe { (fns.fp().release_display_ext)(self.physical(), display) }
            .result()
            .during("vkReleaseDisplayEXT")?;
        #[cfg(unix)]
        held.let_go((self.physical(), display));
        Ok(())
    }
}

fn non_null(display: vk::DisplayKHR) -> Option<vk::DisplayKHR> {
    (display != vk::DisplayKHR::null()).then_some(display)
}
