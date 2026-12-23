//! Tests for the image usages that need a feature.

use ash::vk::ImageUsageFlags as U;

use super::usage_rules::unmet_usage;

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
    ];
    for (usage, features) in cases {
        let unmet = unmet_usage(plain | usage, |_| false).unwrap();
        assert_eq!(unmet.feature(), features[0], "{usage:?}");
        for feature in features {
            let unmet = unmet_usage(plain | usage, |name| name == *feature);
            assert!(unmet.is_none(), "{usage:?} with {feature}");
        }
    }
}
