//! Swapchain creation, image acquisition and presentation.

#[expect(
    unsafe_code,
    reason = "creates a swapchain and its views and semaphores"
)]
mod create;
#[cfg(test)]
#[expect(unsafe_code, reason = "acquires, clears and presents images")]
mod device_tests;
#[expect(unsafe_code, reason = "acquires, presents and releases images")]
mod present;
mod rules;
#[cfg(test)]
mod rules_tests;
#[expect(unsafe_code, reason = "waits for presents and sets latency markers")]
mod timing;
mod timing_rules;
#[cfg(test)]
mod timing_rules_tests;

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use tracing::warn;

use self::rules::{is_over, AcquiredImages};
pub use self::rules::{SwapchainDesc, SwapchainError};
pub use self::timing::LatencySleepMode;
use self::timing_rules::PresentIds;
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::surface::WindowSurface;

/// How long to wait for a swapchain image, or for an image's last present
/// to finish, before giving up on the frame.
///
/// Bounded so a hidden Wayland window, which may never release an image under
/// FIFO, cannot hang the main thread.
const ACQUIRE_TIMEOUT_NS: u64 = 100_000_000;

/// Why a retired swapchain is refused.
const REPLACED: &str = "the swapchain was replaced by a newer one";

/// A swapchain, its image views, and one render-finished semaphore per image.
///
/// Vulkan wants most calls on a swapchain made one at a time, so those take
/// it mutably, and sharing one isn't enough to acquire from it:
///
/// ```compile_fail,E0596
/// use bevy_vulkan_rhi::swapchain::Swapchain;
///
/// unsafe fn acquire(shared: &Swapchain, semaphore: ash::vk::Semaphore) {
///     let _ = unsafe { shared.acquire(semaphore) };
/// }
/// ```
pub struct Swapchain {
    device: Arc<DeviceShared>,
    swapchain_fn: ash::khr::swapchain::Device,
    /// Kept alive until this swapchain is destroyed.
    surface: Arc<WindowSurface>,
    /// Set once a newer swapchain was made from this one, or tried to be.
    retired: bool,
    handle: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    /// One for each image. With deferred allocation, an image has no memory,
    /// and so can't have a view, before it is first acquired.
    views: Vec<Option<vk::ImageView>>,
    /// Indexed by image, not by frame: an image's semaphore is free again once the
    /// image is re-acquired, which a per-frame semaphore cannot guarantee.
    render_finished: Vec<vk::Semaphore>,
    /// With `swapchainMaintenance1`, one fence per image, signaled once the
    /// image's last present no longer uses its semaphore; empty otherwise.
    present_fences: Vec<vk::Fence>,
    /// Which images the caller holds.
    acquired: AcquiredImages,
    /// Modes a present may switch to; empty when it may not switch.
    switchable_modes: Vec<vk::PresentModeKHR>,
    format: vk::SurfaceFormatKHR,
    extent: vk::Extent2D,
    present_mode: vk::PresentModeKHR,
    /// Whether it was made ready for NVIDIA low latency mode.
    low_latency: bool,
    /// The present IDs used so far.
    present_ids: PresentIds,
}

/// What a present carries beyond its image.
#[derive(Clone, Copy, Debug, Default)]
pub struct PresentOptions<'a> {
    /// A mode to switch to from this present on; one of the description's
    /// switchable modes.
    pub mode: Option<vk::PresentModeKHR>,
    /// An ID to wait for with [`Swapchain::wait_for_present`], above every
    /// earlier one. Needs `presentId`.
    pub id: Option<u64>,
    /// The parts of the image that changed, as a hint; `None` for all of
    /// it. Needs `VK_KHR_incremental_present`.
    pub changed: Option<&'a [vk::RectLayerKHR]>,
}

/// An acquired image, ready to render into.
#[derive(Clone, Copy)]
pub struct AcquiredImage {
    /// Index into the swapchain's images.
    pub index: u32,
    /// The image itself.
    pub image: vk::Image,
    /// A color attachment view of the image.
    pub view: vk::ImageView,
    /// Signal this when rendering is done; presentation waits on it. It is
    /// free to signal from when the image is acquired, and not before.
    pub render_finished: vk::Semaphore,
}

/// Result of trying to acquire an image.
pub enum Acquire {
    /// An image is ready. `suboptimal` asks for a rebuild after this frame.
    Ready {
        /// The image to render into.
        image: AcquiredImage,
        /// Whether the swapchain no longer matches the surface exactly.
        suboptimal: bool,
    },
    /// No image within the timeout; skip this frame.
    NotReady,
    /// The swapchain must be rebuilt before rendering.
    OutOfDate,
}

impl Swapchain {
    /// Builds a swapchain for the window's current size, or returns `None` when it has no area.
    /// It replaces `old`, as [`Self::with_desc`] describes.
    pub fn new(
        device: &Arc<DeviceShared>,
        surface: &Arc<WindowSurface>,
        window_size: (u32, u32),
        requested_present_mode: Option<vk::PresentModeKHR>,
        old: Option<&mut Swapchain>,
    ) -> Result<Option<Self>, VulkanError> {
        let desc = SwapchainDesc {
            present_mode: requested_present_mode,
            ..SwapchainDesc::default()
        };
        Self::with_desc(device, surface, window_size, &desc, old)
    }

    /// The device it was made on.
    pub fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// The images, in index order.
    pub fn images(&self) -> &[vk::Image] {
        &self.images
    }

    /// Format and color space of the images.
    pub fn format(&self) -> vk::SurfaceFormatKHR {
        self.format
    }

    /// Size of the images.
    pub fn extent(&self) -> vk::Extent2D {
        self.extent
    }

    /// The present mode it was made with.
    pub fn present_mode(&self) -> vk::PresentModeKHR {
        self.present_mode
    }

    /// The swapchain handle.
    pub fn raw(&self) -> vk::SwapchainKHR {
        self.handle
    }

    /// Refuses a swapchain that a newer one replaced.
    fn check_current(&self) -> Result<(), SwapchainError> {
        if self.retired {
            Err(SwapchainError::Invalid(REPLACED))
        } else {
            Ok(())
        }
    }

    /// Marks this swapchain as replaced by one about to be made for
    /// `surface` on `device`, and returns its handle.
    fn retire_for(
        &mut self,
        device: &Arc<DeviceShared>,
        surface: &Arc<WindowSurface>,
    ) -> Result<vk::SwapchainKHR, SwapchainError> {
        if !Arc::ptr_eq(&self.device, device) {
            return Err(SwapchainError::Invalid(
                "the old swapchain is from another device",
            ));
        }
        if !Arc::ptr_eq(&self.surface, surface) {
            return Err(SwapchainError::Invalid(
                "the old swapchain is for another surface",
            ));
        }
        self.check_current()?;
        self.retired = true;
        Ok(self.handle)
    }

    /// Waits for every present to let go of its semaphore, bounded.
    #[expect(unsafe_code, reason = "waits for the present fences")]
    fn wait_for_presents(&self) -> Result<(), VulkanError> {
        if self.present_fences.is_empty() {
            return Ok(());
        }
        // SAFETY: the fences belong to this device.
        let result = unsafe {
            self.device
                .device
                .wait_for_fences(&self.present_fences, true, 1_000_000_000)
        };
        self.device
            .noted(result, "vkWaitForFences (present fences)")
    }

    /// Whether what `waited` for the end of some work may be destroyed. If
    /// not, it may still be in use, so leaking it is safer; this logs that
    /// `leaked` is.
    fn may_destroy(&self, waited: &Result<(), VulkanError>, leaked: &str) -> bool {
        let over = is_over(waited, self.device.is_loss_confirmed());
        if let Err(error) = waited
            && !over
        {
            warn!("Swapchain work never finished ({error}); leaking {leaked}");
        }
        over
    }
}

#[expect(unsafe_code, reason = "destroys the swapchain and what it owns")]
impl Drop for Swapchain {
    fn drop(&mut self) {
        if !self.may_destroy(&self.device.wait_idle(), "the swapchain") {
            // Vulkan wants these destroyed after it.
            core::mem::forget((self.device.clone(), self.surface.clone()));
            return;
        }
        let presents = self.wait_for_presents();
        let presents_over = self.may_destroy(&presents, "its semaphores and present fences");
        let device = &self.device.device;
        // SAFETY: the device is idle or lost, so no submitted work still uses
        // these objects. The semaphores and fences go only if no present
        // still uses them either. The surface outlives the swapchain through
        // the `Arc`.
        unsafe {
            for &view in self.views.iter().flatten() {
                device.destroy_image_view(view, None);
            }
            if presents_over {
                for &semaphore in &self.render_finished {
                    device.destroy_semaphore(semaphore, None);
                }
                for &fence in &self.present_fences {
                    device.destroy_fence(fence, None);
                }
            }
            self.swapchain_fn.destroy_swapchain(self.handle, None);
        }
    }
}

/// The single color mip and layer of a swapchain image.
pub fn color_subresource_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}
