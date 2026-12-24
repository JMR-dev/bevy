//! Checks for clears of the attachments rendered to. No Vulkan calls.

use ash::vk;

use super::CommandError;

/// Checks clears of `attachments` in `rects` fit the rendering in progress. It
/// has `colors` color attachments, if that is known, and renders several views if
/// `multiview`.
pub(super) fn check_clears(
    attachments: &[vk::ClearAttachment],
    rects: &[vk::ClearRect],
    colors: Option<u32>,
    multiview: bool,
) -> Result<(), CommandError> {
    if attachments.is_empty() || rects.is_empty() {
        return Err(CommandError::Invalid(
            "a clear names an attachment and a rectangle",
        ));
    }
    let exists = |clear: &vk::ClearAttachment| {
        let is_color = clear.aspect_mask.contains(vk::ImageAspectFlags::COLOR);
        !is_color || colors.is_none_or(|colors| clear.color_attachment < colors)
    };
    if !attachments.iter().all(exists) {
        return Err(CommandError::Invalid(
            "a clear names a color attachment of the rendering",
        ));
    }
    let is_empty = |clear: &vk::ClearRect| {
        let vk::Extent2D { width, height } = clear.rect.extent;
        width == 0 || height == 0 || clear.layer_count == 0
    };
    if rects.iter().any(is_empty) {
        return Err(CommandError::Invalid("a cleared rectangle isn't empty"));
    }
    let is_first_layer =
        |clear: &vk::ClearRect| clear.base_array_layer == 0 && clear.layer_count == 1;
    if multiview && !rects.iter().all(is_first_layer) {
        return Err(CommandError::Invalid(
            "clears with multiview name the first layer, which is all views",
        ));
    }
    Ok(())
}
