//! Which attachments a secondary list may say it inherits. No Vulkan calls.

use ash::vk;

use super::CommandError;
use crate::device::is_one_sample_count;
use crate::image::aspects;

/// The rendering a secondary list says it runs inside.
#[derive(Clone, Copy, Debug)]
pub(super) struct Inherited<'a> {
    pub(super) colors: &'a [vk::Format],
    pub(super) depth: vk::Format,
    pub(super) stencil: vk::Format,
    pub(super) samples: vk::SampleCountFlags,
}

/// Checks `inherited` names one sample count, at most `max_colors` color
/// formats, and formats that make the attachments it says, given `features`,
/// what each format supports with any tiling.
pub(super) fn check_inherited(
    inherited: &Inherited<'_>,
    max_colors: u32,
    features: impl Fn(vk::Format) -> vk::FormatFeatureFlags2,
) -> Result<(), CommandError> {
    let colors = u32::try_from(inherited.colors.len()).unwrap_or(u32::MAX);
    if colors > max_colors {
        return Err(CommandError::OverLimit {
            what: "maxColorAttachments",
            value: colors,
            max: max_colors,
        });
    }
    let color_attachment = vk::FormatFeatureFlags2::COLOR_ATTACHMENT;
    let depth_stencil = vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT;
    let renders = |format, feature| is_unset(format) || features(format).contains(feature);
    let has = |format, aspect| is_unset(format) || aspects(format).contains(aspect);
    let (depth, stencil) = (inherited.depth, inherited.stencil);
    let rules = [
        (
            inherited
                .colors
                .iter()
                .all(|&format| renders(format, color_attachment)),
            "an inherited color format can't be a color attachment",
        ),
        (
            has(depth, vk::ImageAspectFlags::DEPTH) && renders(depth, depth_stencil),
            "an inherited depth format can't be a depth attachment",
        ),
        (
            has(stencil, vk::ImageAspectFlags::STENCIL) && renders(stencil, depth_stencil),
            "an inherited stencil format can't be a stencil attachment",
        ),
        (
            is_unset(depth) || is_unset(stencil) || depth == stencil,
            "inherited depth and stencil formats are the same when both are set",
        ),
        (
            is_one_sample_count(inherited.samples),
            "inherited rendering has exactly one sample count",
        ),
    ];
    match rules.iter().find(|(met, _)| !met) {
        Some(&(_, broken)) => Err(CommandError::Invalid(broken)),
        None => Ok(()),
    }
}

fn is_unset(format: vk::Format) -> bool {
    format == vk::Format::UNDEFINED
}
