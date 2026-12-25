//! Choosing DRM format modifiers for an image and checking the plane
//! layouts an import names. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::shape_rules::first_broken;
use super::{ImageDesc, ImageError};

/// One modifier a format offers, from `VkDrmFormatModifierProperties2EXT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrmModifier {
    /// The modifier, as DRM defines it.
    pub modifier: u64,
    /// How many memory planes an image with it has.
    pub plane_count: u32,
    /// What images with it can do.
    pub features: vk::FormatFeatureFlags2,
}

/// Plane layouts that don't fit the modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlaneError {
    /// The modifier needs one layout per plane, at most four.
    #[error("{given} plane layouts for a modifier with {expected} planes")]
    Count {
        /// The modifier's plane count.
        expected: u32,
        /// The layouts given.
        given: usize,
    },
}

/// Each usage and the format feature it needs.
const USAGE_FEATURES: [(vk::ImageUsageFlags, vk::FormatFeatureFlags2); 6] = [
    (
        vk::ImageUsageFlags::TRANSFER_SRC,
        vk::FormatFeatureFlags2::TRANSFER_SRC,
    ),
    (
        vk::ImageUsageFlags::TRANSFER_DST,
        vk::FormatFeatureFlags2::TRANSFER_DST,
    ),
    (
        vk::ImageUsageFlags::SAMPLED,
        vk::FormatFeatureFlags2::SAMPLED_IMAGE,
    ),
    (
        vk::ImageUsageFlags::STORAGE,
        vk::FormatFeatureFlags2::STORAGE_IMAGE,
    ),
    (
        vk::ImageUsageFlags::COLOR_ATTACHMENT,
        vk::FormatFeatureFlags2::COLOR_ATTACHMENT,
    ),
    (
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
        vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT,
    ),
];

/// Memory planes' aspects, by plane index.
const MEMORY_PLANES: [vk::ImageAspectFlags; 4] = [
    vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
    vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
    vk::ImageAspectFlags::MEMORY_PLANE_2_EXT,
    vk::ImageAspectFlags::MEMORY_PLANE_3_EXT,
];

/// The format features `usage` needs.
pub(crate) fn features_for_usage(usage: vk::ImageUsageFlags) -> vk::FormatFeatureFlags2 {
    USAGE_FEATURES
        .iter()
        .filter(|(flag, _)| usage.contains(*flag))
        .fold(vk::FormatFeatureFlags2::empty(), |all, (_, feature)| {
            all | *feature
        })
}

/// Checks an image like `desc` may be tiled by a DRM format modifier, on a device
/// whose shading rate images are `nvidia`'s, by the `shadingRateImage` feature.
pub(crate) fn check_tiled_by_modifier(
    desc: &ImageDesc<'_>,
    nvidia: bool,
) -> Result<(), ImageError> {
    let rates = vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR;
    let is_nvidias = nvidia && desc.usage.contains(rates);
    let is_subsampled = desc.flags.contains(vk::ImageCreateFlags::SUBSAMPLED_EXT);
    first_broken(&[(
        !is_nvidias && !is_subsampled,
        "NVIDIA's shading rate images and subsampled images are tiled optimally",
    )])
}

/// The single-plane modifiers in `listed` with every feature in `needed`.
/// Images with more planes would need disjoint memory, which isn't
/// supported here.
pub(crate) fn usable_modifiers(
    listed: &[DrmModifier],
    needed: vk::FormatFeatureFlags2,
) -> Vec<u64> {
    listed
        .iter()
        .filter(|listed| listed.plane_count == 1 && listed.features.contains(needed))
        .map(|listed| listed.modifier)
        .collect()
}

/// Checks there is one layout per plane of a modifier with `plane_count`.
#[cfg(unix)]
pub(crate) fn check_planes(
    plane_count: u32,
    layouts: &[vk::SubresourceLayout],
) -> Result<(), PlaneError> {
    let in_range = (1..=MEMORY_PLANES.len()).contains(&layouts.len());
    if in_range && layouts.len() == plane_count as usize {
        Ok(())
    } else {
        Err(PlaneError::Count {
            expected: plane_count,
            given: layouts.len(),
        })
    }
}

/// The aspect that names memory plane `plane`.
pub(crate) fn memory_plane_aspect(plane: u32) -> Option<vk::ImageAspectFlags> {
    MEMORY_PLANES.get(plane as usize).copied()
}
