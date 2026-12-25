//! Which dynamic states a graphics pipeline may declare, and the feature or
//! extension each needs. No Vulkan calls.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::DynamicState as S;

use super::PipelineError;
use crate::capabilities::capability::Feature;
use crate::capabilities::feature_set::FeatureSet;

/// What a dynamic state needs beyond Vulkan 1.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Core,
    Feature(Feature),
    /// Any one of these extensions.
    Extension(&'static [&'static CStr]),
}

const LINE_RASTERIZATION: &[&CStr] = &[
    ash::khr::line_rasterization::NAME,
    ash::ext::line_rasterization::NAME,
];

const SAMPLE_LOCATIONS: &[&CStr] = &[ash::ext::sample_locations::NAME];
const DISCARD_RECTANGLES: &[&CStr] = &[ash::ext::discard_rectangles::NAME];
const W_SCALING: &[&CStr] = &[ash::nv::clip_space_w_scaling::NAME];
const SHADING_RATE: &[&CStr] = &[ash::khr::fragment_shading_rate::NAME];
const SHADING_RATE_IMAGE: &[&CStr] = &[ash::nv::shading_rate_image::NAME];

/// Every dynamic state the recorder can set, with what it needs.
const RULES: [(S, Need); 71] = [
    (S::VIEWPORT, Need::Core),
    (S::SCISSOR, Need::Core),
    (S::FRAGMENT_SHADING_RATE_KHR, Need::Extension(SHADING_RATE)),
    (S::LINE_WIDTH, Need::Core),
    (S::DEPTH_BIAS, Need::Core),
    (S::BLEND_CONSTANTS, Need::Core),
    (S::DEPTH_BOUNDS, Need::Core),
    (S::STENCIL_COMPARE_MASK, Need::Core),
    (S::STENCIL_WRITE_MASK, Need::Core),
    (S::STENCIL_REFERENCE, Need::Core),
    (S::CULL_MODE, Need::Core),
    (S::FRONT_FACE, Need::Core),
    (S::PRIMITIVE_TOPOLOGY, Need::Core),
    (S::VIEWPORT_WITH_COUNT, Need::Core),
    (S::SCISSOR_WITH_COUNT, Need::Core),
    (S::VERTEX_INPUT_BINDING_STRIDE, Need::Core),
    (S::DEPTH_TEST_ENABLE, Need::Core),
    (S::DEPTH_WRITE_ENABLE, Need::Core),
    (S::DEPTH_COMPARE_OP, Need::Core),
    (S::DEPTH_BOUNDS_TEST_ENABLE, Need::Core),
    (S::STENCIL_TEST_ENABLE, Need::Core),
    (S::STENCIL_OP, Need::Core),
    (S::RASTERIZER_DISCARD_ENABLE, Need::Core),
    (S::DEPTH_BIAS_ENABLE, Need::Core),
    (S::PRIMITIVE_RESTART_ENABLE, Need::Core),
    (
        S::LOGIC_OP_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE2_LOGIC_OP),
    ),
    (
        S::PATCH_CONTROL_POINTS_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE2_PATCH_CONTROL_POINTS),
    ),
    (
        S::VERTEX_INPUT_EXT,
        Need::Feature(Feature::VERTEX_INPUT_DYNAMIC_STATE),
    ),
    (
        S::COLOR_WRITE_ENABLE_EXT,
        Need::Feature(Feature::COLOR_WRITE_ENABLE),
    ),
    (S::LINE_STIPPLE_KHR, Need::Extension(LINE_RASTERIZATION)),
    (S::SAMPLE_LOCATIONS_EXT, Need::Extension(SAMPLE_LOCATIONS)),
    (
        S::DISCARD_RECTANGLE_EXT,
        Need::Extension(DISCARD_RECTANGLES),
    ),
    (
        S::DISCARD_RECTANGLE_ENABLE_EXT,
        Need::Extension(DISCARD_RECTANGLES),
    ),
    (
        S::DISCARD_RECTANGLE_MODE_EXT,
        Need::Extension(DISCARD_RECTANGLES),
    ),
    (S::VIEWPORT_W_SCALING_NV, Need::Extension(W_SCALING)),
    (
        S::VIEWPORT_SHADING_RATE_PALETTE_NV,
        Need::Extension(SHADING_RATE_IMAGE),
    ),
    (
        S::VIEWPORT_COARSE_SAMPLE_ORDER_NV,
        Need::Extension(SHADING_RATE_IMAGE),
    ),
    (
        S::EXCLUSIVE_SCISSOR_NV,
        Need::Feature(Feature::EXCLUSIVE_SCISSOR),
    ),
    (
        S::EXCLUSIVE_SCISSOR_ENABLE_NV,
        Need::Feature(Feature::EXCLUSIVE_SCISSOR),
    ),
    (
        S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
        Need::Feature(Feature::ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE),
    ),
    (
        S::TESSELLATION_DOMAIN_ORIGIN_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_TESSELLATION_DOMAIN_ORIGIN),
    ),
    (
        S::DEPTH_CLAMP_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLAMP_ENABLE),
    ),
    (
        S::POLYGON_MODE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_POLYGON_MODE),
    ),
    (
        S::RASTERIZATION_SAMPLES_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_RASTERIZATION_SAMPLES),
    ),
    (
        S::SAMPLE_MASK_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_SAMPLE_MASK),
    ),
    (
        S::ALPHA_TO_COVERAGE_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_ALPHA_TO_COVERAGE_ENABLE),
    ),
    (
        S::ALPHA_TO_ONE_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_ALPHA_TO_ONE_ENABLE),
    ),
    (
        S::LOGIC_OP_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_LOGIC_OP_ENABLE),
    ),
    (
        S::COLOR_BLEND_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ENABLE),
    ),
    (
        S::COLOR_BLEND_EQUATION_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_EQUATION),
    ),
    (
        S::COLOR_WRITE_MASK_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_WRITE_MASK),
    ),
    (
        S::RASTERIZATION_STREAM_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_RASTERIZATION_STREAM),
    ),
    (
        S::CONSERVATIVE_RASTERIZATION_MODE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_CONSERVATIVE_RASTERIZATION_MODE),
    ),
    (
        S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_EXTRA_PRIMITIVE_OVERESTIMATION_SIZE),
    ),
    (
        S::DEPTH_CLIP_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_ENABLE),
    ),
    (
        S::SAMPLE_LOCATIONS_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_SAMPLE_LOCATIONS_ENABLE),
    ),
    (
        S::COLOR_BLEND_ADVANCED_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ADVANCED),
    ),
    (
        S::PROVOKING_VERTEX_MODE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_PROVOKING_VERTEX_MODE),
    ),
    (
        S::LINE_RASTERIZATION_MODE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_LINE_RASTERIZATION_MODE),
    ),
    (
        S::LINE_STIPPLE_ENABLE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_LINE_STIPPLE_ENABLE),
    ),
    (
        S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE),
    ),
    (
        S::VIEWPORT_W_SCALING_ENABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_VIEWPORT_W_SCALING_ENABLE),
    ),
    (
        S::VIEWPORT_SWIZZLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_VIEWPORT_SWIZZLE),
    ),
    (
        S::COVERAGE_TO_COLOR_ENABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_ENABLE),
    ),
    (
        S::COVERAGE_TO_COLOR_LOCATION_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_LOCATION),
    ),
    (
        S::COVERAGE_MODULATION_MODE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_MODE),
    ),
    (
        S::COVERAGE_MODULATION_TABLE_ENABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE_ENABLE),
    ),
    (
        S::COVERAGE_MODULATION_TABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE),
    ),
    (
        S::COVERAGE_REDUCTION_MODE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_COVERAGE_REDUCTION_MODE),
    ),
    (
        S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_REPRESENTATIVE_FRAGMENT_TEST_ENABLE),
    ),
    (
        S::SHADING_RATE_IMAGE_ENABLE_NV,
        Need::Feature(Feature::EXTENDED_DYNAMIC_STATE3_SHADING_RATE_IMAGE_ENABLE),
    ),
];

/// The dynamic states that version 2 of an extension added, with what a device
/// without it lacks.
const SECOND_VERSIONS: [(S, &CStr, &str); 3] = [
    (
        S::DISCARD_RECTANGLE_ENABLE_EXT,
        ash::ext::discard_rectangles::NAME,
        "version 2 of VK_EXT_discard_rectangles",
    ),
    (
        S::DISCARD_RECTANGLE_MODE_EXT,
        ash::ext::discard_rectangles::NAME,
        "version 2 of VK_EXT_discard_rectangles",
    ),
    (
        S::EXCLUSIVE_SCISSOR_ENABLE_NV,
        ash::nv::scissor_exclusive::NAME,
        "version 2 of VK_NV_scissor_exclusive",
    ),
];

/// The features and extensions the rules name that a device has on, and
/// how far its dynamic states reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DynamicFeatures {
    features: Vec<Feature>,
    extensions: Vec<&'static CStr>,
    /// The states of [`SECOND_VERSIONS`] whose extension is new enough.
    second_versions: Vec<S>,
    /// Whether a dynamic topology can be of another class than the
    /// pipeline's.
    pub any_topology: bool,
}

impl DynamicFeatures {
    /// Those of the rules' needs that `enabled` features and `extensions`
    /// meet, with a dynamic topology of any class if `any_topology`.
    pub fn of(enabled: &FeatureSet, extensions: &[&CStr], any_topology: bool) -> Self {
        let mut on = Self {
            any_topology,
            ..Self::default()
        };
        for (_, need) in RULES {
            match need {
                Need::Core => {}
                Need::Feature(feature) => {
                    if enabled.has(feature) {
                        on.features.push(feature);
                    }
                }
                Need::Extension(names) => on
                    .extensions
                    .extend(names.iter().filter(|name| extensions.contains(name))),
            }
        }
        on
    }

    /// The same, on a driver whose extensions have the versions `version` says.
    pub fn with_versions(mut self, version: impl Fn(&CStr) -> u32) -> Self {
        let new_enough = SECOND_VERSIONS
            .iter()
            .filter(|(_, extension, _)| version(extension) >= 2);
        self.second_versions = new_enough.map(|(state, ..)| *state).collect();
        self
    }

    /// Every need met, for tests of the rules themselves.
    #[cfg(test)]
    pub fn all() -> Self {
        let mut on = Self::default().with_versions(|_| 2);
        for (_, need) in RULES {
            match need {
                Need::Core => {}
                Need::Feature(feature) => on.features.push(feature),
                Need::Extension(names) => on.extensions.extend(names),
            }
        }
        on
    }

    fn meets(&self, need: Need) -> Result<(), PipelineError> {
        match need {
            Need::Core => Ok(()),
            Need::Feature(feature) if self.features.contains(&feature) => Ok(()),
            Need::Feature(feature) => Err(PipelineError::FeatureNotEnabled(feature.name())),
            Need::Extension(names) if names.iter().any(|n| self.extensions.contains(n)) => Ok(()),
            Need::Extension(names) => Err(PipelineError::NeedsExtension(
                names
                    .first()
                    .and_then(|name| name.to_str().ok())
                    .unwrap_or("an extension"),
            )),
        }
    }
}

/// Checks a pipeline may declare `states`: each is one the recorder can
/// set, its feature or extension is on and new enough, and pairs Vulkan forbids
/// are absent.
pub fn check_dynamic_states(
    states: &[vk::DynamicState],
    features: &DynamicFeatures,
) -> Result<(), PipelineError> {
    for state in states {
        let (_, need) =
            RULES
                .iter()
                .find(|(known, _)| known == state)
                .ok_or(PipelineError::Invalid(
                    "the recorder can't set that dynamic state yet",
                ))?;
        features.meets(*need)?;
        let added_later = SECOND_VERSIONS.iter().find(|(added, ..)| added == state);
        if let Some((_, _, needed)) = added_later
            && !features.second_versions.contains(state)
        {
            return Err(PipelineError::NeedsExtension(needed));
        }
    }
    check_pairs(states)
}

fn check_pairs(states: &[vk::DynamicState]) -> Result<(), PipelineError> {
    let has = |state| states.contains(&state);
    let counted = has(S::VIEWPORT_WITH_COUNT);
    let rules = [
        (
            counted == has(S::SCISSOR_WITH_COUNT),
            "viewport and scissor counts are dynamic together",
        ),
        (
            !(counted && (has(S::VIEWPORT) || has(S::SCISSOR))),
            "counted viewports and scissors replace the fixed-count states",
        ),
        (
            !(has(S::VERTEX_INPUT_EXT) && has(S::VERTEX_INPUT_BINDING_STRIDE)),
            "a dynamic vertex input sets the binding strides too",
        ),
        // Pipelines have no fixed overestimation size to go with the mode.
        (
            !has(S::CONSERVATIVE_RASTERIZATION_MODE_EXT)
                || has(S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT),
            "a dynamic conservative mode needs a dynamic overestimation size",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some(&(_, reason)) => Err(PipelineError::Invalid(reason)),
        None => Ok(()),
    }
}
