//! Unit tests for what allows the extended dynamic state setters.

use super::dynamic_support::check_setter;
use super::CommandError;
use crate::capabilities::capability::Feature;

const POLYGON_MODE: &str = "extendedDynamicState3PolygonMode";

/// Extensions, and the features of the setters that exist only beside them,
/// as the registry lists them for `VK_EXT_extended_dynamic_state3` and
/// `VK_EXT_shader_object` alike.
const COMPANIONS: [(&str, &[&str]); 16] = [
    (
        "VK_EXT_transform_feedback",
        &["extendedDynamicState3RasterizationStream"],
    ),
    (
        "VK_EXT_conservative_rasterization",
        &[
            "extendedDynamicState3ConservativeRasterizationMode",
            "extendedDynamicState3ExtraPrimitiveOverestimationSize",
        ],
    ),
    (
        "VK_EXT_depth_clip_enable",
        &["extendedDynamicState3DepthClipEnable"],
    ),
    (
        "VK_EXT_sample_locations",
        &["extendedDynamicState3SampleLocationsEnable"],
    ),
    (
        "VK_EXT_blend_operation_advanced",
        &["extendedDynamicState3ColorBlendAdvanced"],
    ),
    (
        "VK_EXT_provoking_vertex",
        &["extendedDynamicState3ProvokingVertexMode"],
    ),
    ("VK_EXT_line_rasterization", LINES),
    ("VK_KHR_line_rasterization", LINES),
    (
        "VK_EXT_depth_clip_control",
        &["extendedDynamicState3DepthClipNegativeOneToOne"],
    ),
    (
        "VK_NV_clip_space_w_scaling",
        &["extendedDynamicState3ViewportWScalingEnable"],
    ),
    (
        "VK_NV_viewport_swizzle",
        &["extendedDynamicState3ViewportSwizzle"],
    ),
    (
        "VK_NV_fragment_coverage_to_color",
        &[
            "extendedDynamicState3CoverageToColorEnable",
            "extendedDynamicState3CoverageToColorLocation",
        ],
    ),
    (
        "VK_NV_framebuffer_mixed_samples",
        &[
            "extendedDynamicState3CoverageModulationMode",
            "extendedDynamicState3CoverageModulationTableEnable",
            "extendedDynamicState3CoverageModulationTable",
        ],
    ),
    (
        "VK_NV_shading_rate_image",
        &["extendedDynamicState3ShadingRateImageEnable"],
    ),
    (
        "VK_NV_representative_fragment_test",
        &["extendedDynamicState3RepresentativeFragmentTestEnable"],
    ),
    (
        "VK_NV_coverage_reduction_mode",
        &["extendedDynamicState3CoverageReductionMode"],
    ),
];
const LINES: &[&str] = &[
    "extendedDynamicState3LineRasterizationMode",
    "extendedDynamicState3LineStippleEnable",
];

#[test]
fn a_setters_own_feature_or_shader_objects_allow_it() {
    assert!(matches!(
        check_setter(Feature::new(POLYGON_MODE), |_| false),
        Err(CommandError::FeatureNotEnabled(POLYGON_MODE))
    ));
    for on in [POLYGON_MODE, "shaderObject"] {
        let setter = Feature::new(POLYGON_MODE);
        assert!(check_setter(setter, |needed| needed.name() == on).is_ok());
    }
}

#[test]
fn some_setters_exist_only_beside_an_extension() {
    for (extension, features) in COMPANIONS {
        for &feature in features {
            for allows in [feature, "shaderObject"] {
                let setter = Feature::new(feature);
                let alone = check_setter(setter, |needed| needed.name() == allows);
                assert!(
                    matches!(alone, Err(CommandError::NeedsExtension(_))),
                    "{feature} by {allows}: {alone:?}"
                );
                let beside = check_setter(setter, |needed| {
                    needed.name() == allows || needed.name() == extension
                });
                assert!(beside.is_ok(), "{feature} by {allows}: {beside:?}");
            }
        }
    }
}
