//! Viewport and scissor checks against the device's limits. No Vulkan calls.

use ash::vk;

use super::CommandError;
use crate::device::DeviceShared;

/// The limits viewports and scissors are checked against.
#[derive(Clone, Copy, Debug)]
pub struct ViewportLimits {
    /// `maxViewports`.
    pub max_viewports: u32,
    /// `maxViewportDimensions`.
    pub max_dimensions: [u32; 2],
    /// `viewportBoundsRange`.
    pub bounds: [f32; 2],
    /// Whether `multiViewport` is enabled.
    pub multi_viewport: bool,
}

impl ViewportLimits {
    /// The device's limits.
    pub fn of(device: &DeviceShared) -> Self {
        let limits = device.limits();
        Self {
            max_viewports: limits.max_viewports,
            max_dimensions: limits.max_viewport_dimensions,
            bounds: limits.viewport_bounds_range,
            multi_viewport: device.enabled_features().core().multi_viewport == vk::TRUE,
        }
    }
}

/// Checks `count` slots from `first` fit the device.
pub(super) fn check_slots(
    first: u32,
    count: usize,
    limits: &ViewportLimits,
) -> Result<(), CommandError> {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    if count == 0 {
        return Err(CommandError::Invalid(
            "at least one viewport, scissor or palette is set",
        ));
    }
    if (first > 0 || count > 1) && !limits.multi_viewport {
        return Err(CommandError::FeatureNotEnabled("multiViewport"));
    }
    let end = first.saturating_add(count);
    if end > limits.max_viewports {
        return Err(CommandError::OverLimit {
            what: "maxViewports",
            value: end,
            max: limits.max_viewports,
        });
    }
    Ok(())
}

/// Checks viewports set from slot `first`. Depth stays in 0..=1, since
/// `VK_EXT_depth_range_unrestricted` isn't wrapped yet.
pub fn check_viewports(
    first: u32,
    viewports: &[vk::Viewport],
    limits: &ViewportLimits,
) -> Result<(), CommandError> {
    check_slots(first, viewports.len(), limits)?;
    match viewports.iter().find(|viewport| !viewport_fits(viewport, limits)) {
        Some(_) => Err(CommandError::Invalid(
            "viewports have positive width, fit maxViewportDimensions and viewportBoundsRange, and depth in 0..=1",
        )),
        None => Ok(()),
    }
}

fn viewport_fits(viewport: &vk::Viewport, limits: &ViewportLimits) -> bool {
    let [low, high] = limits.bounds;
    let bounds = low..=high;
    let unit = 0.0..=1.0;
    let bottom = viewport.y + viewport.height;
    viewport.width > 0.0
        && viewport.width <= limits.max_dimensions[0] as f32
        && viewport.height.abs() <= limits.max_dimensions[1] as f32
        && bounds.contains(&viewport.x)
        && bounds.contains(&(viewport.x + viewport.width))
        && bounds.contains(&viewport.y)
        && bounds.contains(&bottom)
        && unit.contains(&viewport.min_depth)
        && unit.contains(&viewport.max_depth)
}

/// Checks scissors set from slot `first`.
pub fn check_scissors(
    first: u32,
    scissors: &[vk::Rect2D],
    limits: &ViewportLimits,
) -> Result<(), CommandError> {
    check_slots(first, scissors.len(), limits)?;
    if scissors.iter().all(rect_fits) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "scissors have non-negative offsets that don't overflow",
        ))
    }
}

/// Whether `rect` starts at a non-negative offset and its far edge fits an
/// `i32`, as scissor-like rectangles must.
pub(crate) fn rect_fits(rect: &vk::Rect2D) -> bool {
    let in_range = |offset: i32, extent: u32| {
        offset >= 0
            && i32::try_from(extent).is_ok_and(|extent| offset.checked_add(extent).is_some())
    };
    in_range(rect.offset.x, rect.extent.width) && in_range(rect.offset.y, rect.extent.height)
}
