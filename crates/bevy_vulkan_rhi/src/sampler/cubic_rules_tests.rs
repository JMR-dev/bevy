//! Tests for when filters can be cubic.

use ash::vk::Filter;

use super::cubic_rules::{check_cubic, CubicFiltering};
use super::SamplerError;

#[test]
fn cubic_filters_follow_the_extensions() {
    let with = |ext, img| CubicFiltering { ext, img };
    let missing = Err(SamplerError::Invalid(
        "cubic filters need VK_EXT_filter_cubic or VK_IMG_filter_cubic",
    ));
    let averages = Err(SamplerError::Invalid(
        "cubic min or max filtering needs VK_EXT_filter_cubic",
    ));
    let cubic = [Filter::LINEAR, Filter::CUBIC_EXT];
    let plain = [Filter::LINEAR, Filter::NEAREST];
    let cases = [
        (plain, true, with(false, false), Ok(())),
        (cubic, false, with(false, false), missing),
        (cubic, false, with(false, true), Ok(())),
        (cubic, true, with(false, true), averages),
        (cubic, true, with(true, false), Ok(())),
        (cubic, true, with(true, true), Ok(())),
    ];
    for (filters, min_or_max, enabled, expected) in cases {
        assert_eq!(
            check_cubic(&filters, min_or_max, enabled),
            expected,
            "{filters:?} {min_or_max} {enabled:?}"
        );
    }
}
