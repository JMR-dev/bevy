//! Discard rectangles (`VK_EXT_discard_rectangles`), viewport W scaling
//! (`VK_NV_clip_space_w_scaling`) and exclusive scissors
//! (`VK_NV_scissor_exclusive`) in a graphics pipeline: their description,
//! checks and create infos. Each count fixed here is how many the
//! recorder sets when the state is dynamic.

use ash::vk;

use super::PipelineError;
use crate::capabilities::capability::Feature;
use crate::commands::rect_fits;
use crate::device::{extension_properties, DeviceShared};
use crate::non_empty::non_empty;

/// Optional per-viewport state from vendor extensions; all off by default.
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewportExtras<'a> {
    /// Rectangles whose fragments are kept (inclusive) or discarded
    /// (exclusive), at most `maxDiscardRectangles`.
    pub discard_rectangles: Option<(vk::DiscardRectangleModeEXT, &'a [vk::Rect2D])>,
    /// Turns W scaling on, one scaling per viewport at least.
    pub w_scalings: Option<&'a [vk::ViewportWScalingNV]>,
    /// Rectangles whose fragments are discarded, one per viewport at least.
    pub exclusive_scissors: Option<&'a [vk::Rect2D]>,
}

/// What the device allows of [`ViewportExtras`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportExtraLimits {
    /// `maxDiscardRectangles`, or `None` without `VK_EXT_discard_rectangles`.
    pub max_discard_rectangles: Option<u32>,
    /// Whether `VK_NV_clip_space_w_scaling` is enabled.
    pub w_scaling: bool,
    /// Whether `exclusiveScissor` is on.
    pub exclusive_scissor: bool,
    /// `maxViewports`.
    pub max_viewports: u32,
}

impl ViewportExtraLimits {
    /// The device's extensions, features and limits for the extras.
    pub fn of(device: &DeviceShared) -> Self {
        let discard = extension_properties::<vk::PhysicalDeviceDiscardRectanglePropertiesEXT>(
            device,
            ash::ext::discard_rectangles::NAME,
        );
        Self {
            max_discard_rectangles: discard.map(|p| p.max_discard_rectangles),
            w_scaling: device
                .enabled_extensions()
                .contains(&ash::nv::clip_space_w_scaling::NAME),
            exclusive_scissor: device.has(Feature::EXCLUSIVE_SCISSOR),
            max_viewports: device.limits().max_viewports,
        }
    }
}

/// Checks `extras` against `limits`, for a pipeline with `viewports`.
pub fn check_viewport_extras(
    extras: &ViewportExtras<'_>,
    viewports: u32,
    limits: &ViewportExtraLimits,
) -> Result<(), PipelineError> {
    if let Some((_, rectangles)) = extras.discard_rectangles {
        let max = limits
            .max_discard_rectangles
            .ok_or(PipelineError::NeedsExtension("VK_EXT_discard_rectangles"))?;
        under("maxDiscardRectangles", rectangles.len(), max)?;
        check_rects(rectangles)?;
    }
    if let Some(scalings) = extras.w_scalings {
        if !limits.w_scaling {
            return Err(PipelineError::NeedsExtension("VK_NV_clip_space_w_scaling"));
        }
        per_viewport(scalings.len(), viewports, limits.max_viewports)?;
    }
    if let Some(scissors) = extras.exclusive_scissors {
        if !limits.exclusive_scissor {
            return Err(PipelineError::FeatureNotEnabled("exclusiveScissor"));
        }
        per_viewport(scissors.len(), viewports, limits.max_viewports)?;
        check_rects(scissors)?;
    }
    Ok(())
}

fn under(what: &'static str, len: usize, max: u32) -> Result<(), PipelineError> {
    let value = u32::try_from(len).unwrap_or(u32::MAX);
    if value > max {
        return Err(PipelineError::Limit { what, value, max });
    }
    Ok(())
}

fn per_viewport(len: usize, viewports: u32, max: u32) -> Result<(), PipelineError> {
    under("maxViewports", len, max)?;
    if u32::try_from(len).unwrap_or(u32::MAX) < viewports {
        return Err(PipelineError::Invalid(
            "W scalings and exclusive scissors cover every viewport",
        ));
    }
    Ok(())
}

fn check_rects(rects: &[vk::Rect2D]) -> Result<(), PipelineError> {
    if rects.iter().all(rect_fits) {
        Ok(())
    } else {
        Err(PipelineError::Invalid(
            "rectangles have non-negative offsets that don't overflow",
        ))
    }
}

/// The create infos for `extras`, to chain once their pipeline's infos
/// are built.
pub(super) struct ViewportExtraInfos<'a> {
    pub discard: Option<vk::PipelineDiscardRectangleStateCreateInfoEXT<'a>>,
    pub w_scaling: Option<vk::PipelineViewportWScalingStateCreateInfoNV<'a>>,
    pub exclusive: Option<vk::PipelineViewportExclusiveScissorStateCreateInfoNV<'a>>,
}

impl<'a> ViewportExtraInfos<'a> {
    pub(super) fn new(extras: &ViewportExtras<'a>) -> Self {
        Self {
            discard: extras.discard_rectangles.map(|(mode, rectangles)| {
                let info = vk::PipelineDiscardRectangleStateCreateInfoEXT::default()
                    .discard_rectangle_mode(mode);
                match non_empty(rectangles) {
                    Some(rectangles) => info.discard_rectangles(rectangles),
                    None => info,
                }
            }),
            w_scaling: extras.w_scalings.map(|scalings| {
                vk::PipelineViewportWScalingStateCreateInfoNV::default()
                    .viewport_w_scaling_enable(true)
                    .viewport_w_scalings(scalings)
            }),
            exclusive: extras.exclusive_scissors.map(|scissors| {
                let info = vk::PipelineViewportExclusiveScissorStateCreateInfoNV::default();
                match non_empty(scissors) {
                    Some(scissors) => info.exclusive_scissors(scissors),
                    None => info,
                }
            }),
        }
    }
}
