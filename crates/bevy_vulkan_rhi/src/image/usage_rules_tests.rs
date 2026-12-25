//! Tests for the image usages that need a feature.

use ash::vk::{Format, ImageCreateFlags as F, ImageUsageFlags as U, SampleCountFlags as Samples};

use super::usage_rules::{check_usage_fits, unmet_usage};
use super::{ImageDesc, ImageError};

#[test]
fn transient_images_are_only_attachments_and_not_sparse() {
    let transient = U::TRANSIENT_ATTACHMENT;
    let color = transient | U::COLOR_ATTACHMENT;
    let depth = transient | U::DEPTH_STENCIL_ATTACHMENT;
    let sparse = F::SPARSE_BINDING;
    let invalid = |reason| Err(ImageError::Invalid(reason));
    let attached = invalid("a transient image is an attachment and nothing else");
    let cases = [
        (U::SAMPLED, F::empty(), Ok(())),
        (U::SAMPLED, sparse, Ok(())),
        (color, F::empty(), Ok(())),
        (depth | U::INPUT_ATTACHMENT, F::empty(), Ok(())),
        (transient, F::empty(), attached),
        (color | U::STORAGE, F::empty(), attached),
        (color, sparse, invalid("a transient image isn't sparse")),
        (
            U::empty(),
            F::empty(),
            invalid("an image has at least one usage"),
        ),
        (
            U::INVOCATION_MASK_HUAWEI,
            F::empty(),
            invalid("invocation masks are tiled linearly, and no image here is"),
        ),
    ];
    for (usage, flags, expected) in cases {
        let desc = ImageDesc {
            flags,
            ..ImageDesc::new("image", Format::R8G8B8A8_UNORM, usage)
        };
        let checked = check_usage_fits(&desc, false);
        assert_eq!(checked, expected, "{usage:?} {flags:?}");
    }
}

#[test]
fn only_multisampled_storage_images_need_their_feature() {
    let refused = Err(ImageError::Invalid(
        "multisampled storage images need the shaderStorageImageMultisample feature",
    ));
    let cases = [
        (U::STORAGE, Samples::TYPE_1, false, Ok(())),
        (U::SAMPLED, Samples::TYPE_4, false, Ok(())),
        (U::STORAGE | U::SAMPLED, Samples::TYPE_4, false, refused),
        (U::STORAGE, Samples::TYPE_4, true, Ok(())),
    ];
    for (usage, samples, enabled, expected) in cases {
        let desc = ImageDesc {
            samples,
            ..ImageDesc::new("image", Format::R8G8B8A8_UNORM, usage)
        };
        let checked = check_usage_fits(&desc, enabled);
        assert_eq!(checked, expected, "{usage:?} {samples:?} {enabled}");
    }
}

#[test]
fn some_usages_need_one_of_their_features() {
    let plain = U::SAMPLED | U::COLOR_ATTACHMENT;
    assert!(unmet_usage(plain, |_| false).is_none());
    let cases = [
        (
            U::ATTACHMENT_FEEDBACK_LOOP_EXT,
            &["attachmentFeedbackLoopLayout"][..],
        ),
        (U::HOST_TRANSFER_EXT, &["hostImageCopy"]),
        (
            U::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
            &["attachmentFragmentShadingRate", "shadingRateImage"],
        ),
        (U::FRAGMENT_DENSITY_MAP_EXT, &["fragmentDensityMap"]),
        (U::SAMPLE_WEIGHT_QCOM, &["textureSampleWeighted"]),
        (U::SAMPLE_BLOCK_MATCH_QCOM, &["textureBlockMatch"]),
    ];
    for (usage, features) in cases {
        let unmet = unmet_usage(plain | usage, |_| false).unwrap();
        assert_eq!(unmet.feature(), features[0], "{usage:?}");
        for feature in features {
            let unmet = unmet_usage(plain | usage, |asked| asked.name() == *feature);
            assert!(unmet.is_none(), "{usage:?} with {feature}");
        }
    }
}
