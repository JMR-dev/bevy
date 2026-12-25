//! What allows the extended dynamic state setters: for pipelines, a feature
//! of each setter's own; for shader objects, `shaderObject`. Either way,
//! some setters exist only beside another extension. No Vulkan calls.

use core::ffi::CStr;

use super::CommandError;
use crate::capabilities::capability::{Capability, Feature};

const LINE_RASTERIZATION: &[&CStr] = &[
    ash::ext::line_rasterization::NAME,
    ash::khr::line_rasterization::NAME,
];

/// The setters that exist only beside another extension, by their own
/// feature, with the extensions, any one of which will do. Without one, the
/// driver may lack the function, and calling it would abort.
const BESIDE: [(Feature, &[&CStr]); 20] = [
    (
        Feature::EXTENDED_DYNAMIC_STATE3_RASTERIZATION_STREAM,
        &[ash::ext::transform_feedback::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_CONSERVATIVE_RASTERIZATION_MODE,
        &[ash::ext::conservative_rasterization::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_EXTRA_PRIMITIVE_OVERESTIMATION_SIZE,
        &[ash::ext::conservative_rasterization::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_ENABLE,
        &[ash::ext::depth_clip_enable::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_SAMPLE_LOCATIONS_ENABLE,
        &[ash::ext::sample_locations::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ADVANCED,
        &[ash::ext::blend_operation_advanced::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_PROVOKING_VERTEX_MODE,
        &[ash::ext::provoking_vertex::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_LINE_RASTERIZATION_MODE,
        LINE_RASTERIZATION,
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_LINE_STIPPLE_ENABLE,
        LINE_RASTERIZATION,
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE,
        &[ash::ext::depth_clip_control::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_VIEWPORT_W_SCALING_ENABLE,
        &[ash::nv::clip_space_w_scaling::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_VIEWPORT_SWIZZLE,
        &[ash::nv::viewport_swizzle::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_ENABLE,
        &[ash::nv::fragment_coverage_to_color::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_LOCATION,
        &[ash::nv::fragment_coverage_to_color::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_MODE,
        &[ash::nv::framebuffer_mixed_samples::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE_ENABLE,
        &[ash::nv::framebuffer_mixed_samples::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE,
        &[ash::nv::framebuffer_mixed_samples::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_SHADING_RATE_IMAGE_ENABLE,
        &[ash::nv::shading_rate_image::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_REPRESENTATIVE_FRAGMENT_TEST_ENABLE,
        &[ash::nv::representative_fragment_test::NAME],
    ),
    (
        Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_REDUCTION_MODE,
        &[ash::nv::coverage_reduction_mode::NAME],
    ),
];

/// Checks the setter whose own feature is `feature` may be called, given
/// which features and extensions are on.
pub(super) fn check_setter(
    feature: Feature,
    has: impl Fn(Capability) -> bool,
) -> Result<(), CommandError> {
    if !has(feature.into()) && !has(Feature::SHADER_OBJECT.into()) {
        return Err(CommandError::FeatureNotEnabled(feature.name()));
    }
    let beside = BESIDE.iter().find(|(setter, _)| *setter == feature);
    let has_one = |extensions: &[&'static CStr]| {
        let mut extensions = extensions.iter();
        extensions.any(|name| has(Capability::Extension(name)))
    };
    match beside {
        Some((_, extensions)) if !has_one(extensions) => {
            let first = Capability::Extension(extensions[0]);
            Err(CommandError::NeedsExtension(first.name()))
        }
        _ => Ok(()),
    }
}
