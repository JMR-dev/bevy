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
    /// Whether depth can leave 0..=1, with `VK_EXT_depth_range_unrestricted`.
    pub unrestricted_depth: bool,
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
            unrestricted_depth: unrestricted_depth(device),
        }
    }
}

/// Whether `device` takes depths outside 0..=1.
pub(super) fn unrestricted_depth(device: &DeviceShared) -> bool {
    device
        .enabled_extensions()
        .contains(&ash::ext::depth_range_unrestricted::NAME)
}

/// Checks `min` and `max` are depth bounds, in 0..=1 unless `unrestricted`.
pub(super) fn check_depth_bounds(
    min: f32,
    max: f32,
    unrestricted: bool,
) -> Result<(), CommandError> {
    if !(depth_fits(min, unrestricted) && depth_fits(max, unrestricted)) {
        return Err(CommandError::Invalid(
            "depth bounds lie within 0..=1 without VK_EXT_depth_range_unrestricted",
        ));
    }
    if min > max {
        return Err(CommandError::Invalid(
            "the lower depth bound is at most the upper one",
        ));
    }
    Ok(())
}

fn depth_fits(depth: f32, unrestricted: bool) -> bool {
    (0.0..=1.0).contains(&depth) || (unrestricted && !depth.is_nan())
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

/// Checks viewports set from slot `first`.
pub fn check_viewports(
    first: u32,
    viewports: &[vk::Viewport],
    limits: &ViewportLimits,
) -> Result<(), CommandError> {
    check_slots(first, viewports.len(), limits)?;
    match viewports.iter().find(|viewport| !viewport_fits(viewport, limits)) {
        Some(_) => Err(CommandError::Invalid(
            "viewports have positive width, fit maxViewportDimensions and viewportBoundsRange, and depth in 0..=1 without VK_EXT_depth_range_unrestricted",
        )),
        None => Ok(()),
    }
}

fn viewport_fits(viewport: &vk::Viewport, limits: &ViewportLimits) -> bool {
    let [low, high] = limits.bounds;
    let bounds = low..=high;
    let bottom = viewport.y + viewport.height;
    viewport.width > 0.0
        && viewport.width <= limits.max_dimensions[0] as f32
        && viewport.height.abs() <= limits.max_dimensions[1] as f32
        && bounds.contains(&viewport.x)
        && bounds.contains(&(viewport.x + viewport.width))
        && bounds.contains(&viewport.y)
        && bounds.contains(&bottom)
        && depth_fits(viewport.min_depth, limits.unrestricted_depth)
        && depth_fits(viewport.max_depth, limits.unrestricted_depth)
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
