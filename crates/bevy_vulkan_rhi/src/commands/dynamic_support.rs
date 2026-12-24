//! What allows the extended dynamic state setters: for pipelines, a feature
//! of each setter's own; for shader objects, `shaderObject`. Either way,
//! some setters exist only beside another extension. No Vulkan calls.

use super::CommandError;

const LINE_RASTERIZATION: &[&str] = &["VK_EXT_line_rasterization", "VK_KHR_line_rasterization"];

/// The setters that exist only beside another extension, by their own
/// feature, with the extensions, any one of which will do. Without one, the
/// driver may lack the function, and calling it would abort.
const BESIDE: [(&str, &[&str]); 20] = [
    (
        "extendedDynamicState3RasterizationStream",
        &["VK_EXT_transform_feedback"],
    ),
    (
        "extendedDynamicState3ConservativeRasterizationMode",
        &["VK_EXT_conservative_rasterization"],
    ),
    (
        "extendedDynamicState3ExtraPrimitiveOverestimationSize",
        &["VK_EXT_conservative_rasterization"],
    ),
    (
        "extendedDynamicState3DepthClipEnable",
        &["VK_EXT_depth_clip_enable"],
    ),
    (
        "extendedDynamicState3SampleLocationsEnable",
        &["VK_EXT_sample_locations"],
    ),
    (
        "extendedDynamicState3ColorBlendAdvanced",
        &["VK_EXT_blend_operation_advanced"],
    ),
    (
        "extendedDynamicState3ProvokingVertexMode",
        &["VK_EXT_provoking_vertex"],
    ),
    (
        "extendedDynamicState3LineRasterizationMode",
        LINE_RASTERIZATION,
    ),
    ("extendedDynamicState3LineStippleEnable", LINE_RASTERIZATION),
    (
        "extendedDynamicState3DepthClipNegativeOneToOne",
        &["VK_EXT_depth_clip_control"],
    ),
    (
        "extendedDynamicState3ViewportWScalingEnable",
        &["VK_NV_clip_space_w_scaling"],
    ),
    (
        "extendedDynamicState3ViewportSwizzle",
        &["VK_NV_viewport_swizzle"],
    ),
    (
        "extendedDynamicState3CoverageToColorEnable",
        &["VK_NV_fragment_coverage_to_color"],
    ),
    (
        "extendedDynamicState3CoverageToColorLocation",
        &["VK_NV_fragment_coverage_to_color"],
    ),
    (
        "extendedDynamicState3CoverageModulationMode",
        &["VK_NV_framebuffer_mixed_samples"],
    ),
    (
        "extendedDynamicState3CoverageModulationTableEnable",
        &["VK_NV_framebuffer_mixed_samples"],
    ),
    (
        "extendedDynamicState3CoverageModulationTable",
        &["VK_NV_framebuffer_mixed_samples"],
    ),
    (
        "extendedDynamicState3ShadingRateImageEnable",
        &["VK_NV_shading_rate_image"],
    ),
    (
        "extendedDynamicState3RepresentativeFragmentTestEnable",
        &["VK_NV_representative_fragment_test"],
    ),
    (
        "extendedDynamicState3CoverageReductionMode",
        &["VK_NV_coverage_reduction_mode"],
    ),
];

/// Checks the setter whose own feature is `feature` may be called, given
/// which features and extensions are on.
pub(super) fn check_setter(
    feature: &'static str,
    is_on: impl Fn(&str) -> bool,
) -> Result<(), CommandError> {
    if !is_on(feature) && !is_on("shaderObject") {
        return Err(CommandError::FeatureNotEnabled(feature));
    }
    let beside = BESIDE.iter().find(|(setter, _)| *setter == feature);
    match beside {
        Some((_, extensions)) if !extensions.iter().any(|name| is_on(name)) => {
            Err(CommandError::NeedsExtension(extensions[0]))
        }
        _ => Ok(()),
    }
}
