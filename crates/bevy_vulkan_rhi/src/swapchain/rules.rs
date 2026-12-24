//! Checks a swapchain description against what the surface supports, and
//! tracks which images are acquired. No Vulkan calls.

use alloc::vec;
use alloc::vec::Vec;

use ash::vk;
use thiserror::Error;

use crate::image::format::viewable;
use crate::image::unmet_usage;

/// A refused swapchain description or image operation.
#[derive(Debug, Error)]
pub enum SwapchainError {
    /// The surface doesn't support a choice.
    #[error("the surface doesn't support this {0}")]
    Unsupported(&'static str),
    /// The choice needs a device feature that isn't enabled.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// The call needs an instance or device extension that isn't enabled.
    #[error("this needs {0}")]
    NeedsExtension(&'static str),
    /// Image `0` isn't acquired, so it can't be presented or released.
    #[error("swapchain image {0} isn't acquired")]
    NotAcquired(u32),
    /// The call breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
}

/// What to make a swapchain with, beyond its surface and size.
#[derive(Clone, Copy, Debug)]
pub struct SwapchainDesc<'a> {
    /// The format and color space, or `None` for an sRGB one the surface
    /// offers.
    pub format: Option<vk::SurfaceFormatKHR>,
    /// The present mode to prefer; FIFO when it isn't offered or is `None`.
    /// The shared modes aren't supported.
    pub present_mode: Option<vk::PresentModeKHR>,
    /// Modes a present may switch to without a rebuild, including the one
    /// chosen; empty for none. Needs `swapchainMaintenance1`.
    pub switchable_modes: &'a [vk::PresentModeKHR],
    /// How the images are used. The format must support it all, and at
    /// least one usage must be one that views can have.
    pub usage: vk::ImageUsageFlags,
    /// How the images' alpha blends with other windows; exactly one bit.
    pub composite_alpha: vk::CompositeAlphaFlagsKHR,
    /// How the images scale when their size differs from the surface's, or
    /// empty for the platform's choice. Needs `swapchainMaintenance1`.
    pub scaling: vk::PresentScalingFlagsEXT,
    /// Allocate each image's memory when it is first acquired. Needs
    /// `swapchainMaintenance1`.
    pub deferred_allocation: bool,
    /// Make the swapchain ready for NVIDIA low latency mode. Needs
    /// `VK_NV_low_latency2`.
    pub low_latency: bool,
}

impl Default for SwapchainDesc<'_> {
    /// An sRGB color target, opaque, under FIFO.
    fn default() -> Self {
        Self {
            format: None,
            present_mode: None,
            switchable_modes: &[],
            usage: vk::ImageUsageFlags::COLOR_ATTACHMENT,
            composite_alpha: vk::CompositeAlphaFlagsKHR::OPAQUE,
            scaling: vk::PresentScalingFlagsEXT::empty(),
            deferred_allocation: false,
            low_latency: false,
        }
    }
}

/// What the surface and device offer a swapchain.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceOffer<'a> {
    /// Format and color space pairs.
    pub formats: &'a [vk::SurfaceFormatKHR],
    /// Image usages.
    pub usage: vk::ImageUsageFlags,
    /// Composite alpha modes.
    pub composite_alpha: vk::CompositeAlphaFlagsKHR,
    /// Modes a present may switch to from the chosen one.
    pub compatible_modes: &'a [vk::PresentModeKHR],
    /// Scaling behaviors under the chosen mode.
    pub scaling: vk::PresentScalingFlagsEXT,
    /// Whether `swapchainMaintenance1` is enabled.
    pub maintenance1: bool,
    /// Whether `VK_NV_low_latency2` is enabled.
    pub low_latency: bool,
}

impl SwapchainDesc<'_> {
    /// Whether the description uses anything `swapchainMaintenance1` adds.
    pub fn needs_maintenance1(&self) -> bool {
        !self.switchable_modes.is_empty() || !self.scaling.is_empty() || self.deferred_allocation
    }
}

/// Checks `desc`, with `format` and `mode` chosen, against `offer`.
pub fn check_desc(
    desc: &SwapchainDesc<'_>,
    format: vk::SurfaceFormatKHR,
    mode: vk::PresentModeKHR,
    offer: &SurfaceOffer<'_>,
) -> Result<(), SwapchainError> {
    if desc.needs_maintenance1() && !offer.maintenance1 {
        return Err(SwapchainError::FeatureNotEnabled("swapchainMaintenance1"));
    }
    if desc.low_latency && !offer.low_latency {
        return Err(SwapchainError::NeedsExtension("VK_NV_low_latency2"));
    }
    if !offer.usage.contains(desc.usage) {
        return Err(SwapchainError::Unsupported("image usage"));
    }
    if !viewable(desc.usage) {
        return Err(SwapchainError::Invalid(
            "swapchain images need a usage that views can have",
        ));
    }
    if !offer.formats.contains(&format) {
        return Err(SwapchainError::Unsupported("format and color space"));
    }
    if desc.composite_alpha.as_raw().count_ones() != 1
        || !offer.composite_alpha.contains(desc.composite_alpha)
    {
        return Err(SwapchainError::Unsupported("composite alpha"));
    }
    check_switchable(desc.switchable_modes, mode, offer.compatible_modes)?;
    check_scaling(desc.scaling, [offer.scaling])
}

/// Checks that `scaling` is one behavior at most, and part of what each of
/// several present modes `offered`.
pub fn check_scaling(
    scaling: vk::PresentScalingFlagsEXT,
    offered: impl IntoIterator<Item = vk::PresentScalingFlagsEXT>,
) -> Result<(), SwapchainError> {
    let one_at_most = scaling.as_raw().count_ones() <= 1;
    if one_at_most && offered.into_iter().all(|offer| offer.contains(scaling)) {
        Ok(())
    } else {
        Err(SwapchainError::Unsupported("present scaling"))
    }
}

/// Checks that every feature `usage` needs `is_on`: a surface may offer
/// usages whatever the device was opened with.
pub fn check_usage_features(
    usage: vk::ImageUsageFlags,
    is_on: impl Fn(&str) -> bool,
) -> Result<(), SwapchainError> {
    match unmet_usage(usage, is_on) {
        Some(gated) => Err(SwapchainError::FeatureNotEnabled(gated.feature())),
        None => Ok(()),
    }
}

/// `VK_PRESENT_MODE_FIFO_LATEST_READY_KHR`, which ash 0.38 doesn't name.
const FIFO_LATEST_READY: vk::PresentModeKHR = vk::PresentModeKHR::from_raw(1_000_361_000);

/// Checks a swapchain can use every one of `modes`, all offered by its
/// surface, given which features `is_on`.
pub fn check_present_modes(
    modes: &[vk::PresentModeKHR],
    is_on: impl Fn(&str) -> bool,
) -> Result<(), SwapchainError> {
    const FEATURE: &str = "presentModeFifoLatestReady";
    let shared = |mode: &vk::PresentModeKHR| {
        [
            vk::PresentModeKHR::SHARED_DEMAND_REFRESH,
            vk::PresentModeKHR::SHARED_CONTINUOUS_REFRESH,
        ]
        .contains(mode)
    };
    if modes.iter().any(shared) {
        return Err(SwapchainError::Invalid(
            "swapchains of one shared image aren't supported",
        ));
    }
    if modes.contains(&FIFO_LATEST_READY) && !is_on(FEATURE) {
        return Err(SwapchainError::FeatureNotEnabled(FEATURE));
    }
    Ok(())
}

/// Checks that images of `extent` can be made, given the `limits` for
/// their format and usage, which are `None` when it doesn't support them.
pub fn check_image_limits(
    limits: Option<vk::ImageFormatProperties>,
    extent: vk::Extent2D,
) -> Result<(), SwapchainError> {
    let Some(limits) = limits else {
        return Err(SwapchainError::Unsupported("image usage with this format"));
    };
    let max = limits.max_extent;
    if extent.width > max.width || extent.height > max.height {
        return Err(SwapchainError::Unsupported("image size with this format"));
    }
    Ok(())
}

fn check_switchable(
    switchable: &[vk::PresentModeKHR],
    mode: vk::PresentModeKHR,
    compatible: &[vk::PresentModeKHR],
) -> Result<(), SwapchainError> {
    if switchable.is_empty() {
        return Ok(());
    }
    if !switchable.contains(&mode) {
        return Err(SwapchainError::Invalid(
            "switchable present modes include the chosen one",
        ));
    }
    if switchable.iter().any(|mode| !compatible.contains(mode)) {
        return Err(SwapchainError::Unsupported("switchable present modes"));
    }
    Ok(())
}

/// One more image than the most any mode needs, within every mode's
/// limit, so presenting never waits on the driver for a free image.
pub fn choose_image_count_for(capabilities: &[vk::SurfaceCapabilitiesKHR]) -> u32 {
    let needed = capabilities
        .iter()
        .map(|caps| caps.min_image_count)
        .max()
        .unwrap_or(1);
    let limit = capabilities
        .iter()
        .map(|caps| caps.max_image_count)
        .filter(|&max| max != 0)
        .min();
    let desired = needed.saturating_add(1);
    limit.map_or(desired, |limit| desired.min(limit).max(needed))
}

/// Whether the work that was `waited` for no longer uses anything, so that
/// what it used may be destroyed. Nothing runs on a lost device.
pub fn is_over<E>(waited: &Result<(), E>, device_lost: bool) -> bool {
    waited.is_ok() || device_lost
}

/// Which of a swapchain's images are acquired.
#[derive(Debug)]
pub struct AcquiredImages {
    acquired: Vec<bool>,
}

impl AcquiredImages {
    /// A swapchain of `count` images, none acquired.
    pub fn new(count: u32) -> Self {
        Self {
            acquired: vec![false; count as usize],
        }
    }

    /// Records that the driver handed out image `index`.
    pub fn acquire(&mut self, index: u32) -> Result<(), SwapchainError> {
        let slot = self
            .acquired
            .get_mut(index as usize)
            .ok_or(SwapchainError::Invalid(
                "the driver acquired an image past the end",
            ))?;
        if *slot {
            return Err(SwapchainError::Invalid(
                "the driver acquired an image that was already acquired",
            ));
        }
        *slot = true;
        Ok(())
    }

    /// Checks image `index` may be presented, runs `prepare`, the last step
    /// before the present that can fail, and records the image given back.
    /// It stays acquired if `prepare` fails.
    pub fn present<T, E: From<SwapchainError>>(
        &mut self,
        index: u32,
        prepare: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.check_acquired(index)?;
        let prepared = prepare()?;
        self.acquired[index as usize] = false;
        Ok(prepared)
    }

    /// Checks every image in `indices` may be released, then records them
    /// all given back; a refusal changes nothing.
    pub fn release(&mut self, indices: &[u32]) -> Result<(), SwapchainError> {
        if indices.is_empty() {
            return Err(SwapchainError::Invalid(
                "a release names at least one image",
            ));
        }
        let mut left = self.acquired.clone();
        for &index in indices {
            self.check_acquired(index)?;
            if !core::mem::replace(&mut left[index as usize], false) {
                return Err(SwapchainError::Invalid("a release names each image once"));
            }
        }
        self.acquired = left;
        Ok(())
    }

    fn check_acquired(&self, index: u32) -> Result<(), SwapchainError> {
        if self.acquired.get(index as usize) == Some(&true) {
            Ok(())
        } else {
            Err(SwapchainError::NotAcquired(index))
        }
    }
}
