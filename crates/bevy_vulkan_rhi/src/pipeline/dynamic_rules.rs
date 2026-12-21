//! Which dynamic states a graphics pipeline may declare, and the features
//! each needs. No Vulkan calls.

use ash::vk;
use ash::vk::DynamicState as S;

use super::PipelineError;
use crate::capabilities::feature_set::FeatureSet;

/// The optional features dynamic states depend on, as enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DynamicFeatures {
    /// `extendedDynamicState2LogicOp`.
    pub logic_op: bool,
    /// `extendedDynamicState2PatchControlPoints`.
    pub patch_control_points: bool,
    /// `vertexInputDynamicState`.
    pub vertex_input: bool,
    /// `colorWriteEnable`.
    pub color_write: bool,
}

/// The dynamic-state features `enabled` turns on.
pub fn dynamic_features(enabled: &FeatureSet) -> DynamicFeatures {
    let on = |flag: vk::Bool32| flag == vk::TRUE;
    let eds2 = enabled.get::<vk::PhysicalDeviceExtendedDynamicState2FeaturesEXT>();
    DynamicFeatures {
        logic_op: eds2.is_some_and(|f| on(f.extended_dynamic_state2_logic_op)),
        patch_control_points: eds2
            .is_some_and(|f| on(f.extended_dynamic_state2_patch_control_points)),
        vertex_input: enabled
            .get::<vk::PhysicalDeviceVertexInputDynamicStateFeaturesEXT>()
            .is_some_and(|f| on(f.vertex_input_dynamic_state)),
        color_write: enabled
            .get::<vk::PhysicalDeviceColorWriteEnableFeaturesEXT>()
            .is_some_and(|f| on(f.color_write_enable)),
    }
}

/// What a dynamic state needs beyond Vulkan 1.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Core,
    LogicOp,
    PatchControlPoints,
    VertexInput,
    ColorWrite,
}

impl Need {
    fn met_by(self, features: &DynamicFeatures) -> Result<(), PipelineError> {
        let (enabled, name) = match self {
            Self::Core => return Ok(()),
            Self::LogicOp => (features.logic_op, "extendedDynamicState2LogicOp"),
            Self::PatchControlPoints => (
                features.patch_control_points,
                "extendedDynamicState2PatchControlPoints",
            ),
            Self::VertexInput => (features.vertex_input, "vertexInputDynamicState"),
            Self::ColorWrite => (features.color_write, "colorWriteEnable"),
        };
        if enabled {
            Ok(())
        } else {
            Err(PipelineError::FeatureNotEnabled(name))
        }
    }
}

/// Every dynamic state the recorder can set, with what it needs.
const RULES: [(vk::DynamicState, Need); 28] = [
    (S::VIEWPORT, Need::Core),
    (S::SCISSOR, Need::Core),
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
    (S::LOGIC_OP_EXT, Need::LogicOp),
    (S::PATCH_CONTROL_POINTS_EXT, Need::PatchControlPoints),
    (S::VERTEX_INPUT_EXT, Need::VertexInput),
    (S::COLOR_WRITE_ENABLE_EXT, Need::ColorWrite),
];

/// Checks a pipeline may declare `states`: each is one the recorder can
/// set, its features are on, and counted viewports and scissors replace
/// fixed ones together.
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
        need.met_by(features)?;
    }
    let has = |state| states.contains(&state);
    let counted = (has(S::VIEWPORT_WITH_COUNT), has(S::SCISSOR_WITH_COUNT));
    if counted.0 != counted.1 {
        return Err(PipelineError::Invalid(
            "viewport and scissor counts are dynamic together",
        ));
    }
    if counted.0 && (has(S::VIEWPORT) || has(S::SCISSOR)) {
        return Err(PipelineError::Invalid(
            "counted viewports and scissors replace the fixed-count states",
        ));
    }
    if has(S::VERTEX_INPUT_EXT) && has(S::VERTEX_INPUT_BINDING_STRIDE) {
        return Err(PipelineError::Invalid(
            "a dynamic vertex input sets the binding strides too",
        ));
    }
    Ok(())
}
