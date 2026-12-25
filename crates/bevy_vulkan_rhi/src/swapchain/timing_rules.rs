//! Present IDs, what waiting for one gives, and present regions. No Vulkan
//! calls.

use ash::vk;

use super::SwapchainError;

/// Result of waiting for a present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentWait {
    /// The present, or a later one, reached the display.
    Shown,
    /// It didn't within the timeout.
    TimedOut,
    /// The swapchain must be rebuilt, and the present may never be shown.
    OutOfDate,
}

impl PresentWait {
    /// Reads what `vkWaitForPresentKHR` returned, or gives back a failure.
    pub(crate) fn from_result(result: Result<(), vk::Result>) -> Result<Self, vk::Result> {
        match result {
            // `ash` reports `SUBOPTIMAL_KHR` as an error, but it is a success.
            Ok(()) | Err(vk::Result::SUBOPTIMAL_KHR) => Ok(Self::Shown),
            Err(vk::Result::TIMEOUT) => Ok(Self::TimedOut),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(Self::OutOfDate),
            Err(error) => Err(error),
        }
    }
}

/// The present IDs a swapchain has used. ID 0 means "no ID", so it is
/// never recorded.
#[derive(Debug, Default)]
pub(crate) struct PresentIds {
    last: u64,
}

impl PresentIds {
    /// Checks `id` may name the next present: nonzero and above every
    /// earlier one.
    pub(crate) fn check_next(&self, id: u64) -> Result<(), SwapchainError> {
        if id == 0 {
            return Err(SwapchainError::Invalid("present ID 0 means no ID"));
        }
        if id <= self.last {
            return Err(SwapchainError::Invalid(
                "present IDs increase with each present",
            ));
        }
        Ok(())
    }

    /// Records a present with `id`, checked with [`Self::check_next`].
    pub(crate) fn record(&mut self, id: u64) {
        self.last = id;
    }

    /// Checks a wait for present `id` can end: it is nonzero, and a
    /// present at or after it was made.
    pub(crate) fn check_wait(&self, id: u64) -> Result<(), SwapchainError> {
        if id == 0 || id > self.last {
            return Err(SwapchainError::Invalid(
                "a present wait names an ID already presented",
            ));
        }
        Ok(())
    }

    /// The last present ID used, or 0 for none.
    pub(crate) fn last(&self) -> u64 {
        self.last
    }
}

/// Checks each region of a present lies inside the swapchain's first
/// layer, `extent` in size.
pub(crate) fn check_regions(
    regions: &[vk::RectLayerKHR],
    extent: vk::Extent2D,
) -> Result<(), SwapchainError> {
    if regions.iter().all(|region| inside(region, extent)) {
        Ok(())
    } else {
        Err(SwapchainError::Invalid(
            "present regions lie inside the images' first layer",
        ))
    }
}

fn inside(region: &vk::RectLayerKHR, extent: vk::Extent2D) -> bool {
    let (Ok(x), Ok(y)) = (
        u32::try_from(region.offset.x),
        u32::try_from(region.offset.y),
    ) else {
        return false;
    };
    let right = x.checked_add(region.extent.width);
    let bottom = y.checked_add(region.extent.height);
    region.layer == 0
        && right.is_some_and(|right| right <= extent.width)
        && bottom.is_some_and(|bottom| bottom <= extent.height)
}
