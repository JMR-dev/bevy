//! Every row of the tables that say what can't be enabled together.

use alloc::vec::Vec;
use core::ffi::CStr;

use crate::capabilities::feature_rules::{exclusive_pair, unrobust_update};
use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::lookup_tests::named;
use crate::capabilities::registry::extensions;

/// The features and extensions among `names`, as a request has them.
fn enabled(names: &[&str]) -> (FeatureSet, Vec<&'static CStr>) {
    let (extension_names, features): (Vec<&str>, Vec<&str>) =
        names.iter().partition(|name| name.starts_with("VK_"));
    let listed = |name: &str| {
        let info = extensions().find(|info| info.name.to_str() == Ok(name));
        info.unwrap_or_else(|| panic!("{name} is not an extension"))
            .name
    };
    let extensions = extension_names.into_iter().map(listed).collect();
    (named(&features), extensions)
}

#[test]
fn every_pair_that_excludes_each_other_is_refused() {
    let pairs = [
        (
            "VK_KHR_buffer_device_address",
            "VK_EXT_buffer_device_address",
        ),
        ("descriptorBuffer", "VK_AMD_shader_fragment_mask"),
        ("shadingRateImage", "pipelineFragmentShadingRate"),
        ("shadingRateImage", "primitiveFragmentShadingRate"),
        ("shadingRateImage", "attachmentFragmentShadingRate"),
        ("fragmentDensityMap", "pipelineFragmentShadingRate"),
        ("fragmentDensityMap", "primitiveFragmentShadingRate"),
        ("fragmentDensityMap", "attachmentFragmentShadingRate"),
    ];
    for (first, second) in pairs {
        let (features, extensions) = enabled(&[first, second]);
        let refused = exclusive_pair(&features, &extensions);
        assert_eq!(refused, Some((first, second)));
        for alone in [first, second] {
            let (features, extensions) = enabled(&[alone]);
            assert_eq!(exclusive_pair(&features, &extensions), None, "{alone}");
        }
    }
}

#[test]
fn every_buffer_updated_after_binding_may_exclude_robust_access() {
    let robust = "robustBufferAccess";
    for update in [
        "descriptorBindingUniformBufferUpdateAfterBind",
        "descriptorBindingStorageBufferUpdateAfterBind",
        "descriptorBindingUniformTexelBufferUpdateAfterBind",
        "descriptorBindingStorageTexelBufferUpdateAfterBind",
    ] {
        let both = named(&[robust, update]);
        assert_eq!(unrobust_update(&both, false), Some((robust, update)));
        assert_eq!(unrobust_update(&both, true), None, "{update}");
        assert_eq!(unrobust_update(&named(&[update]), false), None, "{update}");
    }
}
