//! Which levels, layers and aspects of an image a range may name. No
//! Vulkan calls.

use ash::vk;

use super::format::{aspects, plane_count};

const PLANES: [vk::ImageAspectFlags; 3] = [
    vk::ImageAspectFlags::PLANE_0,
    vk::ImageAspectFlags::PLANE_1,
    vk::ImageAspectFlags::PLANE_2,
];

/// How many of `total` levels or layers `count` from `base` covers, or
/// `None` when it covers none or runs past them. `vk::REMAINING_MIP_LEVELS`
/// and `vk::REMAINING_ARRAY_LAYERS` cover the rest.
pub(super) fn covered(base: u32, count: u32, total: u32) -> Option<u32> {
    const {
        assert!(vk::REMAINING_MIP_LEVELS == vk::REMAINING_ARRAY_LAYERS);
    }
    let left = total.checked_sub(base)?;
    let covered = if count == vk::REMAINING_MIP_LEVELS {
        left
    } else {
        count
    };
    (1..=left).contains(&covered).then_some(covered)
}

/// The planes of `format` that can be named by themselves; none unless
/// it's multi-planar.
pub(super) fn planes(format: vk::Format) -> &'static [vk::ImageAspectFlags] {
    match plane_count(format) {
        1 => &[],
        count => &PLANES[..count as usize],
    }
}

/// Whether `aspect` is one or more of `format`'s aspects, or one plane.
pub(super) fn has_aspect(format: vk::Format, aspect: vk::ImageAspectFlags) -> bool {
    let whole = !aspect.is_empty() && aspects(format).contains(aspect);
    whole || planes(format).contains(&aspect)
}
