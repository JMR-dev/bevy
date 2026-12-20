//! Swapchain creation, image acquisition and presentation.

use alloc::sync::Arc;

use ash::vk;
use tracing::{error, info};

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::surface::WindowSurface;
use crate::surface_config::{
    choose_extent, choose_image_count, choose_present_mode, choose_surface_format,
};

/// How long to wait for a swapchain image before skipping the frame.
///
/// Bounded so a hidden Wayland window, which may never release an image under
/// FIFO, cannot hang the main thread.
const ACQUIRE_TIMEOUT_NS: u64 = 100_000_000;

/// A swapchain, its image views, and one render-finished semaphore per image.
pub struct Swapchain {
    device: Arc<DeviceShared>,
    swapchain_fn: ash::khr::swapchain::Device,
    /// Keeps the surface alive until this swapchain is destroyed.
    _surface: Arc<WindowSurface>,
    handle: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    /// Indexed by image, not by frame: an image's semaphore is free again once the
    /// image is re-acquired, which a per-frame semaphore cannot guarantee.
    render_finished: Vec<vk::Semaphore>,
    /// Format and color space of the images.
    pub format: vk::SurfaceFormatKHR,
    /// Size of the images.
    pub extent: vk::Extent2D,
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
    /// Signal this when rendering is done; presentation waits on it.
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
    pub fn new(
        device: &Arc<DeviceShared>,
        surface: &Arc<WindowSurface>,
        window_size: (u32, u32),
        requested_present_mode: Option<vk::PresentModeKHR>,
        old: Option<&Swapchain>,
    ) -> Result<Option<Self>, VulkanError> {
        let support = surface.support(device.physical_device)?;
        let Some(extent) = choose_extent(&support.capabilities, window_size.0, window_size.1)
        else {
            return Ok(None);
        };
        let Some(format) = choose_surface_format(&support.formats) else {
            return Err(VulkanError::Call {
                call: "vkGetPhysicalDeviceSurfaceFormatsKHR (no formats)",
                result: vk::Result::ERROR_FORMAT_NOT_SUPPORTED,
            });
        };
        let present_mode = choose_present_mode(&support.present_modes, requested_present_mode);
        info!(
            "Swapchain {}x{} {:?} {:?} (offered: {:?})",
            extent.width, extent.height, format.format, present_mode, support.present_modes
        );

        let create_info = vk::SwapchainCreateInfoKHR::default()
            .surface(surface.surface)
            .min_image_count(choose_image_count(&support.capabilities))
            .image_format(format.format)
            .image_color_space(format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(support.capabilities.current_transform)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
            .present_mode(present_mode)
            .clipped(true)
            .old_swapchain(old.map_or(vk::SwapchainKHR::null(), |old| old.handle));
        let swapchain_fn = device.swapchain_fn()?.clone();
        // SAFETY: the surface and device are alive, and the parameters were chosen
        // from the surface's reported support.
        let handle = unsafe { swapchain_fn.create_swapchain(&create_info, None) }
            .during("vkCreateSwapchainKHR")?;

        let mut swapchain = Self {
            device: device.clone(),
            swapchain_fn,
            _surface: surface.clone(),
            handle,
            images: Vec::new(),
            views: Vec::new(),
            render_finished: Vec::new(),
            format,
            extent,
        };
        // On failure, `swapchain`'s Drop releases whatever was created so far.
        swapchain.create_per_image_objects()?;
        Ok(Some(swapchain))
    }

    fn create_per_image_objects(&mut self) -> Result<(), VulkanError> {
        let device = &self.device.device;
        // SAFETY: `self.handle` is a live swapchain created on this device.
        self.images = unsafe { self.swapchain_fn.get_swapchain_images(self.handle) }
            .during("vkGetSwapchainImagesKHR")?;
        for &image in &self.images {
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(self.format.format)
                .subresource_range(color_subresource_range());
            // SAFETY: `image` belongs to this swapchain, which outlives the view.
            let view = unsafe { device.create_image_view(&view_info, None) }
                .during("vkCreateImageView")?;
            self.views.push(view);
            // SAFETY: plain object creation on a live device.
            let semaphore =
                unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .during("vkCreateSemaphore")?;
            self.render_finished.push(semaphore);
        }
        Ok(())
    }

    /// Acquires the next image, signaling `image_available` when it is ready for rendering.
    pub fn acquire(&self, image_available: vk::Semaphore) -> Result<Acquire, VulkanError> {
        // SAFETY: the swapchain is live, and `image_available` is unsignaled with no
        // pending operations (the caller waited for the frame that last used it).
        let result = unsafe {
            self.swapchain_fn.acquire_next_image(
                self.handle,
                ACQUIRE_TIMEOUT_NS,
                image_available,
                vk::Fence::null(),
            )
        };
        match result {
            Ok((index, suboptimal)) => Ok(Acquire::Ready {
                image: self.acquired(index),
                suboptimal,
            }),
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => Ok(Acquire::NotReady),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(Acquire::OutOfDate),
            Err(result) => Err(VulkanError::Call {
                call: "vkAcquireNextImageKHR",
                result,
            }),
        }
    }

    fn acquired(&self, index: u32) -> AcquiredImage {
        let slot = index as usize;
        AcquiredImage {
            index,
            image: self.images[slot],
            view: self.views[slot],
            render_finished: self.render_finished[slot],
        }
    }

    /// Presents `image`. Returns `true` when the swapchain should be rebuilt.
    pub fn present(&self, image: &AcquiredImage) -> Result<bool, VulkanError> {
        let wait = [image.render_finished];
        let swapchains = [self.handle];
        let indices = [image.index];
        let present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        // SAFETY: the image was acquired from this swapchain and rendering into it
        // was submitted with `render_finished` as a signal.
        let result = unsafe {
            self.swapchain_fn
                .queue_present(self.device.queue, &present_info)
        };
        match result {
            Ok(suboptimal) => Ok(suboptimal),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(true),
            Err(result) => Err(VulkanError::Call {
                call: "vkQueuePresentKHR",
                result,
            }),
        }
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        let device = &self.device.device;
        // SAFETY: waiting for idle guarantees no submitted work or pending present
        // still uses these objects. Destruction order: views and semaphores, then
        // the swapchain; the surface outlives this through the `Arc`.
        unsafe {
            if let Err(result) = device.device_wait_idle() {
                error!("vkDeviceWaitIdle failed before swapchain destruction: {result}");
            }
            for &view in &self.views {
                device.destroy_image_view(view, None);
            }
            for &semaphore in &self.render_finished {
                device.destroy_semaphore(semaphore, None);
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
