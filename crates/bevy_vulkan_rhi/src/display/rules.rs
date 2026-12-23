//! Checks a display-plane surface against what its display and plane
//! offer. No Vulkan calls.

use ash::vk;
use thiserror::Error;

/// A refused display operation.
#[derive(Debug, Error)]
pub enum DisplayError {
    /// The display or plane doesn't support a choice.
    #[error("the display doesn't support this {0}")]
    Unsupported(&'static str),
    /// The call needs an extension that isn't enabled.
    #[error("this needs {0}")]
    NeedsExtension(&'static str),
}

/// A surface that shows images on a display plane directly.
#[derive(Clone, Copy, Debug)]
pub struct PlaneSurfaceDesc {
    /// The display mode to show, from [`super::Displays::modes`] or
    /// [`super::Displays::create_mode`] for the same display.
    pub mode: vk::DisplayModeKHR,
    /// The plane to show images on.
    pub plane_index: u32,
    /// Where the plane sits among the display's planes; the plane's current
    /// index unless the display can reorder planes.
    pub stack_index: u32,
    /// One transform the display supports.
    pub transform: vk::SurfaceTransformFlagsKHR,
    /// One alpha mode the plane supports in this mode.
    pub alpha: vk::DisplayPlaneAlphaFlagsKHR,
    /// The plane's opacity, from 0 to 1, when `alpha` is `GLOBAL`.
    pub global_alpha: f32,
    /// The size of the images shown.
    pub extent: vk::Extent2D,
}

/// Checks a mode to be made has an area and refreshes.
pub(crate) fn check_mode_parameters(
    parameters: &vk::DisplayModeParametersKHR,
) -> Result<(), DisplayError> {
    let region = parameters.visible_region;
    if region.width > 0 && region.height > 0 && parameters.refresh_rate > 0 {
        Ok(())
    } else {
        Err(DisplayError::Unsupported("mode size or refresh rate"))
    }
}

/// What the display and plane offer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlaneOffer<'a> {
    pub(crate) display: vk::DisplayKHR,
    pub(crate) plane_count: u32,
    pub(crate) plane_displays: &'a [vk::DisplayKHR],
    pub(crate) current_stack_index: u32,
    pub(crate) reorder_possible: bool,
    pub(crate) transforms: vk::SurfaceTransformFlagsKHR,
    pub(crate) alpha: vk::DisplayPlaneAlphaFlagsKHR,
    pub(crate) max_extent: u32,
}

/// Checks `desc` against `offer`, naming the first choice that doesn't fit.
pub(crate) fn check_plane_surface(
    desc: &PlaneSurfaceDesc,
    offer: &PlaneOffer<'_>,
) -> Result<(), DisplayError> {
    let in_range = desc.plane_index < offer.plane_count;
    let checks = [
        (in_range, "plane index"),
        (
            offer.plane_displays.contains(&offer.display),
            "plane for this display",
        ),
        (stack_index_fits(desc.stack_index, offer), "stack index"),
        (
            one_of(desc.alpha.as_raw(), offer.alpha.as_raw()),
            "alpha mode",
        ),
        (global_alpha_fits(desc), "global alpha"),
        (
            one_of(desc.transform.as_raw(), offer.transforms.as_raw()),
            "transform",
        ),
        (extent_fits(desc.extent, offer.max_extent), "extent"),
    ];
    match checks.into_iter().find(|(fits, _)| !fits) {
        Some((_, what)) => Err(DisplayError::Unsupported(what)),
        None => Ok(()),
    }
}

/// A plane that can't be reordered keeps its current stack index.
fn stack_index_fits(stack_index: u32, offer: &PlaneOffer<'_>) -> bool {
    if offer.reorder_possible {
        stack_index < offer.plane_count
    } else {
        stack_index == offer.current_stack_index
    }
}

/// Exactly one bit is chosen, and the offer includes it.
fn one_of(chosen: u32, offered: u32) -> bool {
    chosen.is_power_of_two() && chosen & offered == chosen
}

fn global_alpha_fits(desc: &PlaneSurfaceDesc) -> bool {
    desc.alpha != vk::DisplayPlaneAlphaFlagsKHR::GLOBAL || (0.0..=1.0).contains(&desc.global_alpha)
}

fn extent_fits(extent: vk::Extent2D, max_extent: u32) -> bool {
    let fits = |side: u32| (1..=max_extent).contains(&side);
    fits(extent.width) && fits(extent.height)
}
