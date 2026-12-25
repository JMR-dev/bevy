//! Which usages an image may ask for: ones that go together, and that the
//! device has the features for. No Vulkan calls.

use ash::vk;

use super::shape_rules::{first_broken, SPARSE_FLAGS};
use super::{ImageDesc, ImageError};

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

const GATED_USAGES: [GatedUsage; 6] = [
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
    GatedUsage {
        usage: vk::ImageUsageFlags::SAMPLE_WEIGHT_QCOM,
        features: &["textureSampleWeighted"],
        reason: "sample weight images need the textureSampleWeighted feature",
    },
    GatedUsage {
        usage: vk::ImageUsageFlags::SAMPLE_BLOCK_MATCH_QCOM,
        features: &["textureBlockMatch"],
        reason: "block matching images need the textureBlockMatch feature",
    },
];

/// Checks `desc`'s usages go together, and with its flags and samples, on a
/// device that has multisampled storage images if `multisampled_storage`.
pub(super) fn check_usage_fits(
    desc: &ImageDesc<'_>,
    multisampled_storage: bool,
) -> Result<(), ImageError> {
    use vk::ImageUsageFlags as U;
    let single_sampled = desc.samples == vk::SampleCountFlags::TYPE_1;
    let transient = desc.usage.contains(U::TRANSIENT_ATTACHMENT);
    let attachments = U::COLOR_ATTACHMENT | U::DEPTH_STENCIL_ATTACHMENT | U::INPUT_ATTACHMENT;
    let only_attached = desc.usage.intersects(attachments)
        && (attachments | U::TRANSIENT_ATTACHMENT).contains(desc.usage);
    first_broken(&[
        (!desc.usage.is_empty(), "an image has at least one usage"),
        (
            !desc.usage.contains(U::INVOCATION_MASK_HUAWEI),
            "invocation masks are tiled linearly, and no image here is",
        ),
        (
            !transient || only_attached,
            "a transient image is an attachment and nothing else",
        ),
        (
            !transient || !desc.flags.intersects(SPARSE_FLAGS),
            "a transient image isn't sparse",
        ),
        (
            multisampled_storage || single_sampled || !desc.usage.contains(U::STORAGE),
            "multisampled storage images need the shaderStorageImageMultisample feature",
        ),
    ])
}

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
