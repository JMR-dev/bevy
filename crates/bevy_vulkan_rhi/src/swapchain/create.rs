//! Making a swapchain from a description the surface supports.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use ash::vk;
use tracing::info;

use super::rules::{
    check_desc, check_image_limits, check_present_modes, check_scaling, check_usage_features,
    choose_image_count_for, AcquiredImages, SurfaceOffer,
};
use super::timing_rules::PresentIds;
use super::{Swapchain, SwapchainDesc, SwapchainError};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::image::format::image_format_properties;
use crate::surface::{SurfaceSupport, WindowSurface};
use crate::surface_config::{
    choose_extent, choose_image_count, choose_present_mode, choose_surface_format,
};
use crate::surface_modes::PresentModeSupport;

/// The choices made for a swapchain, checked against the surface.
struct Chosen {
    format: vk::SurfaceFormatKHR,
    mode: vk::PresentModeKHR,
    extent: vk::Extent2D,
    image_count: u32,
    pre_transform: vk::SurfaceTransformFlagsKHR,
}

impl Swapchain {
    /// Builds a swapchain from `desc` for the window's current size, or
    /// returns `None` when it has no area. The device must be able to
    /// present to the surface.
    ///
    /// Passing `old`, a swapchain for the same surface, retires it, even if
    /// making the new one then fails: it can still present the images it
    /// already handed out, but not acquire more or be replaced again.
    pub fn with_desc(
        device: &Arc<DeviceShared>,
        surface: &Arc<WindowSurface>,
        window_size: (u32, u32),
        desc: &SwapchainDesc<'_>,
        old: Option<&mut Swapchain>,
    ) -> Result<Option<Self>, VulkanError> {
        let support = surface.support(device)?;
        let Some(chosen) = choose(device, surface, &support, window_size, desc)? else {
            return Ok(None);
        };
        info!(
            "Swapchain {}x{} {:?} {:?} (offered: {:?})",
            chosen.extent.width,
            chosen.extent.height,
            chosen.format.format,
            chosen.mode,
            support.present_modes
        );
        let swapchain_fn = device.swapchain_fn()?.clone();
        let old = match old {
            Some(old) => old.retire_for(device, surface)?,
            None => vk::SwapchainKHR::null(),
        };
        let created = create_raw(&swapchain_fn, surface, desc, &chosen, old);
        let handle = device.noted(created, "vkCreateSwapchainKHR")?;
        let mut swapchain = Self {
            device: device.clone(),
            swapchain_fn,
            surface: surface.clone(),
            retired: false,
            handle,
            images: Vec::new(),
            views: Vec::new(),
            render_finished: Vec::new(),
            present_fences: Vec::new(),
            acquired: AcquiredImages::new(0),
            switchable_modes: desc.switchable_modes.to_vec(),
            format: chosen.format,
            extent: chosen.extent,
            present_mode: chosen.mode,
            low_latency: desc.low_latency,
            present_ids: PresentIds::default(),
        };
        // On failure, `swapchain`'s Drop releases whatever was created so far.
        swapchain.create_per_image_objects(maintenance1(device))?;
        if !desc.deferred_allocation {
            for index in 0..swapchain.images.len() {
                swapchain.view(index)?;
            }
        }
        Ok(Some(swapchain))
    }

    /// The view of image `index`, made if it doesn't exist yet. With deferred
    /// allocation, the image must have been acquired.
    pub(super) fn view(&mut self, index: usize) -> Result<vk::ImageView, VulkanError> {
        if let Some(view) = self.views[index] {
            return Ok(view);
        }
        let info = vk::ImageViewCreateInfo::default()
            .image(self.images[index])
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(self.format.format)
            .subresource_range(super::color_subresource_range());
        // SAFETY: the image belongs to this swapchain, which outlives the
        // view, and has memory.
        let view = unsafe { self.device.device.create_image_view(&info, None) }
            .during("vkCreateImageView")?;
        self.views[index] = Some(view);
        Ok(view)
    }

    fn create_per_image_objects(&mut self, present_fences: bool) -> Result<(), VulkanError> {
        let device = &self.device.device;
        // SAFETY: `self.handle` is a live swapchain created on this device.
        self.images = unsafe { self.swapchain_fn.get_swapchain_images(self.handle) }
            .during("vkGetSwapchainImagesKHR")?;
        self.acquired = AcquiredImages::new(self.images.len() as u32);
        self.views = vec![None; self.images.len()];
        for _ in &self.images {
            // SAFETY: plain object creation on a live device.
            let semaphore =
                unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .during("vkCreateSemaphore")?;
            self.render_finished.push(semaphore);
            if present_fences {
                // Signaled, since no present has used the image yet.
                let info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
                // SAFETY: plain object creation on a live device.
                let fence = unsafe { device.create_fence(&info, None) }.during("vkCreateFence")?;
                self.present_fences.push(fence);
            }
        }
        Ok(())
    }
}

fn maintenance1(device: &DeviceShared) -> bool {
    device.enabled_features().is_on("swapchainMaintenance1")
}

/// Chooses the format, mode, extent and image count, and checks them and
/// `desc` against the surface; `None` when the window has no area.
fn choose(
    device: &DeviceShared,
    surface: &WindowSurface,
    support: &SurfaceSupport,
    window_size: (u32, u32),
    desc: &SwapchainDesc<'_>,
) -> Result<Option<Chosen>, VulkanError> {
    let caps = &support.capabilities;
    let Some(extent) = choose_extent(caps, window_size.0, window_size.1) else {
        return Ok(None);
    };
    let format = desc
        .format
        .or_else(|| choose_surface_format(&support.formats))
        .ok_or(SwapchainError::Unsupported("format and color space"))?;
    let is_on = |feature: &str| device.enabled_features().is_on(feature);
    let mode = choose_present_mode(&support.present_modes, desc.present_mode);
    check_present_modes(&[mode], is_on)?;
    check_present_modes(desc.switchable_modes, is_on)?;
    let (compatible_modes, scaling) = if desc.needs_maintenance1() {
        let mode_support = surface.mode_support(device, mode)?;
        (mode_support.compatible_modes, mode_support.scaling)
    } else {
        (vec![mode], vk::PresentScalingFlagsEXT::empty())
    };
    let offer = SurfaceOffer {
        formats: &support.formats,
        usage: caps.supported_usage_flags,
        composite_alpha: caps.supported_composite_alpha,
        compatible_modes: &compatible_modes,
        scaling,
        maintenance1: maintenance1(device),
        low_latency: device.extension_fns.low_latency2.is_some(),
    };
    check_desc(desc, format, mode, &offer)?;
    let switchable = desc
        .switchable_modes
        .iter()
        .map(|&mode| surface.mode_support(device, mode))
        .collect::<Result<Vec<_>, _>>()?;
    check_scaling(desc.scaling, switchable.iter().map(|mode| mode.scaling))?;
    check_usage_features(desc.usage, is_on)?;
    let limits = image_limits(device, format.format, desc.usage)?;
    check_image_limits(limits, extent)?;
    Ok(Some(Chosen {
        format,
        mode,
        extent,
        image_count: image_count(caps, &switchable),
        pre_transform: caps.current_transform,
    }))
}

/// The limits for swapchain images of `format` and `usage`, or `None` when
/// the format doesn't support the usage.
fn image_limits(
    device: &DeviceShared,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
) -> Result<Option<vk::ImageFormatProperties>, VulkanError> {
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(format)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(usage);
    image_format_properties(device, &info)
}

/// Enough images for every mode a present may switch to, or for `caps` when
/// it may not switch.
fn image_count(caps: &vk::SurfaceCapabilitiesKHR, switchable: &[PresentModeSupport]) -> u32 {
    if switchable.is_empty() {
        return choose_image_count(caps);
    }
    let per_mode: Vec<_> = switchable.iter().map(|mode| mode.capabilities).collect();
    choose_image_count_for(&per_mode)
}

fn create_raw(
    swapchain_fn: &ash::khr::swapchain::Device,
    surface: &WindowSurface,
    desc: &SwapchainDesc<'_>,
    chosen: &Chosen,
    old: vk::SwapchainKHR,
) -> Result<vk::SwapchainKHR, vk::Result> {
    let mut modes =
        vk::SwapchainPresentModesCreateInfoEXT::default().present_modes(desc.switchable_modes);
    let mut scaling =
        vk::SwapchainPresentScalingCreateInfoEXT::default().scaling_behavior(desc.scaling);
    let mut latency = vk::SwapchainLatencyCreateInfoNV::default().latency_mode_enable(true);
    let flags = if desc.deferred_allocation {
        vk::SwapchainCreateFlagsKHR::DEFERRED_MEMORY_ALLOCATION_EXT
    } else {
        vk::SwapchainCreateFlagsKHR::empty()
    };
    let mut info = vk::SwapchainCreateInfoKHR::default()
        .flags(flags)
        .surface(surface.raw())
        .min_image_count(chosen.image_count)
        .image_format(chosen.format.format)
        .image_color_space(chosen.format.color_space)
        .image_extent(chosen.extent)
        .image_array_layers(1)
        .image_usage(desc.usage)
        .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
        .pre_transform(chosen.pre_transform)
        .composite_alpha(desc.composite_alpha)
        .present_mode(chosen.mode)
        .clipped(true)
        .old_swapchain(old);
    if !desc.switchable_modes.is_empty() {
        info = info.push_next(&mut modes);
    }
    if !desc.scaling.is_empty() {
        info = info.push_next(&mut scaling);
    }
    if desc.low_latency {
        info = info.push_next(&mut latency);
    }
    let _exclusive = surface.exclusive();
    // SAFETY: the surface and device are alive, nothing else uses the surface
    // or the old swapchain meanwhile, and every parameter was checked against
    // the surface's reported support.
    unsafe { swapchain_fn.create_swapchain(&info, None) }
}
