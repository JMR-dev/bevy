//! Image usages that only a device with the right feature on may ask for.
//! No Vulkan calls.

use ash::vk;

/// An image usage that needs a feature.
#[derive(Debug)]
pub(crate) struct GatedUsage {
    usage: vk::ImageUsageFlags,
    /// The features that allow it, any one of which will do.
    features: &'static [&'static str],
    /// Why an image is refused without them.
    pub reason: &'static str,
}

impl GatedUsage {
    /// The feature to ask for.
    pub fn feature(&self) -> &'static str {
        self.features[0]
    }
}

const GATED_USAGES: [GatedUsage; 4] = [
    GatedUsage {
        usage: vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT,
        features: &["attachmentFeedbackLoopLayout"],
        reason: "feedback loop images need the attachmentFeedbackLoopLayout feature",
    },
    GatedUsage {
        usage: vk::ImageUsageFlags::HOST_TRANSFER_EXT,
        features: &["hostImageCopy"],
        reason: "host transfer images need the hostImageCopy feature",
    },
    // The NVIDIA extension's shading rate images have the same usage bit.
    GatedUsage {
        usage: vk::ImageUsageFlags::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
        features: &["attachmentFragmentShadingRate", "shadingRateImage"],
        reason: "shading rate images need the attachmentFragmentShadingRate or \
                 shadingRateImage feature",
    },
    GatedUsage {
        usage: vk::ImageUsageFlags::FRAGMENT_DENSITY_MAP_EXT,
        features: &["fragmentDensityMap"],
        reason: "density map images need the fragmentDensityMap feature",
    },
];

/// The first part of `usage` that needs a feature when none of those that
/// allow it `is_on`.
pub(crate) fn unmet_usage(
    usage: vk::ImageUsageFlags,
    is_on: impl Fn(&str) -> bool,
) -> Option<&'static GatedUsage> {
    GATED_USAGES
        .iter()
        .find(|gated| usage.contains(gated.usage) && !gated.features.iter().any(|name| is_on(name)))
}
