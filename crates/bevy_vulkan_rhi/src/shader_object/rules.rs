//! Shader object rules: which stage may follow which, linking, the stages
//! a draw needs bound, and the dynamic state it needs set. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk::DynamicState as S;
use ash::vk::ShaderCreateFlagsEXT as F;
use ash::vk::ShaderStageFlags as Stage;

use crate::capabilities::capability::{Capability, Feature};
use crate::pipeline::PipelineError;

/// Each stage a shader object may have, the stages that may follow it,
/// and the feature it needs.
const STAGES: [(Stage, Stage, Option<Feature>); 8] = [
    (
        Stage::VERTEX,
        Stage::from_raw(
            Stage::TESSELLATION_CONTROL.as_raw()
                | Stage::GEOMETRY.as_raw()
                | Stage::FRAGMENT.as_raw(),
        ),
        None,
    ),
    (
        Stage::TESSELLATION_CONTROL,
        Stage::TESSELLATION_EVALUATION,
        Some(Feature::TESSELLATION_SHADER),
    ),
    (
        Stage::TESSELLATION_EVALUATION,
        Stage::from_raw(Stage::GEOMETRY.as_raw() | Stage::FRAGMENT.as_raw()),
        Some(Feature::TESSELLATION_SHADER),
    ),
    (
        Stage::GEOMETRY,
        Stage::FRAGMENT,
        Some(Feature::GEOMETRY_SHADER),
    ),
    (Stage::FRAGMENT, Stage::empty(), None),
    (Stage::COMPUTE, Stage::empty(), None),
    (Stage::TASK_EXT, Stage::MESH_EXT, Some(Feature::TASK_SHADER)),
    (Stage::MESH_EXT, Stage::FRAGMENT, Some(Feature::MESH_SHADER)),
];

/// State every graphics draw with shader objects reads.
const RASTERIZATION_STATES: [S; 13] = [
    S::VIEWPORT_WITH_COUNT,
    S::SCISSOR_WITH_COUNT,
    S::RASTERIZER_DISCARD_ENABLE,
    S::CULL_MODE,
    S::FRONT_FACE,
    S::DEPTH_TEST_ENABLE,
    S::DEPTH_WRITE_ENABLE,
    S::DEPTH_BIAS_ENABLE,
    S::STENCIL_TEST_ENABLE,
    S::POLYGON_MODE_EXT,
    S::RASTERIZATION_SAMPLES_EXT,
    S::SAMPLE_MASK_EXT,
    S::ALPHA_TO_COVERAGE_ENABLE_EXT,
];

/// State a bound stage reads, and the feature or extension that adds it,
/// if any.
const STAGE_STATES: [(Stage, S, Option<Capability>); 30] = [
    (Stage::VERTEX, S::PRIMITIVE_TOPOLOGY, None),
    (Stage::VERTEX, S::PRIMITIVE_RESTART_ENABLE, None),
    (Stage::VERTEX, S::VERTEX_INPUT_EXT, None),
    (
        Stage::TESSELLATION_CONTROL,
        S::PATCH_CONTROL_POINTS_EXT,
        None,
    ),
    (
        Stage::TESSELLATION_EVALUATION,
        S::TESSELLATION_DOMAIN_ORIGIN_EXT,
        None,
    ),
    (Stage::FRAGMENT, S::COLOR_BLEND_ENABLE_EXT, None),
    (Stage::FRAGMENT, S::COLOR_WRITE_MASK_EXT, None),
    (
        Stage::FRAGMENT,
        S::LOGIC_OP_ENABLE_EXT,
        Some(Capability::Feature(Feature::LOGIC_OP)),
    ),
    (
        Stage::FRAGMENT,
        S::COLOR_WRITE_ENABLE_EXT,
        Some(Capability::Feature(Feature::COLOR_WRITE_ENABLE)),
    ),
    (
        Stage::FRAGMENT,
        S::ALPHA_TO_ONE_ENABLE_EXT,
        Some(Capability::Feature(Feature::ALPHA_TO_ONE)),
    ),
    (
        Stage::ALL,
        S::DEPTH_BOUNDS_TEST_ENABLE,
        Some(Capability::Feature(Feature::DEPTH_BOUNDS)),
    ),
    (
        Stage::ALL,
        S::DEPTH_CLAMP_ENABLE_EXT,
        Some(Capability::Feature(Feature::DEPTH_CLAMP)),
    ),
    (
        Stage::ALL,
        S::DEPTH_CLIP_ENABLE_EXT,
        Some(Capability::Feature(Feature::DEPTH_CLIP_ENABLE)),
    ),
    (
        Stage::ALL,
        S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT,
        Some(Capability::Feature(Feature::DEPTH_CLIP_CONTROL)),
    ),
    (
        Stage::GEOMETRY,
        S::RASTERIZATION_STREAM_EXT,
        Some(Capability::Feature(Feature::GEOMETRY_STREAMS)),
    ),
    (
        Stage::VERTEX,
        S::PROVOKING_VERTEX_MODE_EXT,
        Some(Capability::Extension(ash::ext::provoking_vertex::NAME)),
    ),
    (
        Stage::FRAGMENT,
        S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
        Some(Capability::Feature(
            Feature::ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE,
        )),
    ),
    (
        Stage::ALL,
        S::CONSERVATIVE_RASTERIZATION_MODE_EXT,
        Some(Capability::Extension(
            ash::ext::conservative_rasterization::NAME,
        )),
    ),
    (
        Stage::ALL,
        S::SAMPLE_LOCATIONS_ENABLE_EXT,
        Some(Capability::Extension(ash::ext::sample_locations::NAME)),
    ),
    (
        Stage::ALL,
        S::DISCARD_RECTANGLE_ENABLE_EXT,
        Some(Capability::Extension(ash::ext::discard_rectangles::NAME)),
    ),
    (
        Stage::ALL,
        S::FRAGMENT_SHADING_RATE_KHR,
        Some(Capability::Feature(Feature::PIPELINE_FRAGMENT_SHADING_RATE)),
    ),
    (
        Stage::ALL,
        S::EXCLUSIVE_SCISSOR_ENABLE_NV,
        Some(Capability::Feature(Feature::EXCLUSIVE_SCISSOR)),
    ),
    (
        Stage::ALL,
        S::VIEWPORT_W_SCALING_ENABLE_NV,
        Some(Capability::Extension(ash::nv::clip_space_w_scaling::NAME)),
    ),
    (
        Stage::ALL,
        S::VIEWPORT_SWIZZLE_NV,
        Some(Capability::Extension(ash::nv::viewport_swizzle::NAME)),
    ),
    (
        Stage::ALL,
        S::COVERAGE_TO_COLOR_ENABLE_NV,
        Some(Capability::Extension(
            ash::nv::fragment_coverage_to_color::NAME,
        )),
    ),
    (
        Stage::ALL,
        S::COVERAGE_MODULATION_MODE_NV,
        Some(Capability::Extension(
            ash::nv::framebuffer_mixed_samples::NAME,
        )),
    ),
    (
        Stage::ALL,
        S::SHADING_RATE_IMAGE_ENABLE_NV,
        Some(Capability::Feature(Feature::SHADING_RATE_IMAGE)),
    ),
    (
        Stage::ALL,
        S::VIEWPORT_COARSE_SAMPLE_ORDER_NV,
        Some(Capability::Feature(Feature::SHADING_RATE_IMAGE)),
    ),
    (
        Stage::ALL,
        S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV,
        Some(Capability::Feature(Feature::REPRESENTATIVE_FRAGMENT_TEST)),
    ),
    (
        Stage::ALL,
        S::COVERAGE_REDUCTION_MODE_NV,
        Some(Capability::Feature(Feature::COVERAGE_REDUCTION_MODE)),
    ),
];

/// Stages a draw needs bound, null or not, however the device is set up.
const BASE_STAGES: Stage = Stage::from_raw(Stage::VERTEX.as_raw() | Stage::FRAGMENT.as_raw());
/// The stages that link, in the order they run. Vertex and mesh shading
/// never mix.
const LINK_ORDER: [Stage; 7] = [
    Stage::VERTEX,
    Stage::TESSELLATION_CONTROL,
    Stage::TESSELLATION_EVALUATION,
    Stage::GEOMETRY,
    Stage::TASK_EXT,
    Stage::MESH_EXT,
    Stage::FRAGMENT,
];
/// Stages that draw meshes instead of vertices.
const MESH_STAGES: Stage = Stage::from_raw(Stage::TASK_EXT.as_raw() | Stage::MESH_EXT.as_raw());

/// One shader of a set made linked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkEntry {
    pub stage: Stage,
    pub next_stage: Stage,
    pub flags: F,
    /// Whether its code is a binary rather than SPIR-V.
    pub binary: bool,
}

/// Checks `stage` is one stage a shader object may have, and that `next`
/// names only stages that may follow it.
pub(crate) fn check_next_stage(stage: Stage, next: Stage) -> Result<(), PipelineError> {
    let (_, allowed, _) =
        STAGES
            .iter()
            .find(|(known, _, _)| *known == stage)
            .ok_or(PipelineError::Invalid(
                "a shader object has one graphics, mesh or compute stage",
            ))?;
    if !allowed.contains(next) {
        return Err(PipelineError::Invalid(
            "the next stage can't follow the shader's stage",
        ));
    }
    Ok(())
}

/// The first feature one of `stages` needs that isn't on, if any, as
/// `has` says.
pub(crate) fn missing_stage_feature(
    stages: Stage,
    has: impl Fn(Capability) -> bool,
) -> Option<&'static str> {
    STAGES
        .iter()
        .filter(|(stage, _, _)| stages.contains(*stage))
        .filter_map(|(_, _, feature)| *feature)
        .find(|feature| !has((*feature).into()))
        .map(Feature::name)
}

/// Checks shaders made linked: at least one, each a different graphics or
/// mesh stage, not both vertex and mesh shading, all from SPIR-V or all
/// from binaries, and each followed by the next.
pub(crate) fn check_link(entries: &[LinkEntry]) -> Result<(), PipelineError> {
    let first = entries
        .first()
        .ok_or(PipelineError::Invalid("linking needs at least one shader"))?;
    let mut seen = Stage::empty();
    for entry in entries {
        if entry.stage == Stage::COMPUTE {
            return Err(PipelineError::Invalid("compute shaders aren't linked"));
        }
        if seen.intersects(entry.stage) {
            return Err(PipelineError::Invalid(
                "linked shaders have one shader per stage",
            ));
        }
        if entry.binary != first.binary {
            return Err(PipelineError::Invalid(
                "linked shaders are all SPIR-V or all binaries",
            ));
        }
        seen |= entry.stage;
    }
    if seen.contains(Stage::VERTEX) && seen.intersects(MESH_STAGES) {
        return Err(PipelineError::Invalid(
            "vertex and mesh shaders aren't linked together",
        ));
    }
    check_link_order(entries, seen)
}

/// Checks each of `entries`, whose stages are `linked`, names the next
/// linked stage as its next, and that a mesh shader expects its task shader.
fn check_link_order(entries: &[LinkEntry], linked: Stage) -> Result<(), PipelineError> {
    for entry in entries {
        let following = LINK_ORDER
            .iter()
            .skip_while(|stage| **stage != entry.stage)
            .skip(1)
            .find(|stage| linked.contains(**stage));
        if following.is_some_and(|stage| entry.next_stage != *stage) {
            return Err(PipelineError::Invalid(
                "a linked shader's next stage must be the next linked shader's",
            ));
        }
        if entry.flags.contains(F::NO_TASK_SHADER) && linked.contains(Stage::TASK_EXT) {
            return Err(PipelineError::Invalid(
                "NO_TASK_SHADER is set beside a linked task shader",
            ));
        }
    }
    Ok(())
}

/// The stages a draw needs a binding for, null or not: vertex and
/// fragment, plus each stage whose feature the device `has`.
pub(crate) fn required_stages(has: impl Fn(Capability) -> bool) -> Stage {
    STAGES
        .iter()
        .filter(|(stage, _, _)| *stage != Stage::COMPUTE)
        .filter(|(_, _, feature)| feature.is_some_and(|feature| has(feature.into())))
        .fold(BASE_STAGES, |stages, (stage, _, _)| stages | *stage)
}

/// Checks a vertex draw may run with shader objects: every `required`
/// stage is `bound`, a vertex shader is among the `shown` (non-null)
/// ones, and no mesh shading stage is.
pub(crate) fn check_draw_stages(
    bound: Stage,
    shown: Stage,
    required: Stage,
) -> Result<(), &'static str> {
    check_bound_stages(bound, required)?;
    if !shown.contains(Stage::VERTEX) {
        return Err("draws need a vertex shader");
    }
    if shown.intersects(MESH_STAGES) {
        return Err("vertex draws need task and mesh stages bound null");
    }
    Ok(())
}

/// Checks every `required` stage is `bound`, as any draw with shader
/// objects needs.
pub(crate) fn check_bound_stages(bound: Stage, required: Stage) -> Result<(), &'static str> {
    if !bound.contains(required) {
        return Err("draws need every graphics stage bound, null or not");
    }
    Ok(())
}

/// The dynamic state a draw with `shown` (non-null) stages reads, given
/// which features and extensions it `has`. With rasterizer discard on, the
/// recorder asks for less. State Vulkan needs only for some values of
/// other state, such as the depth compare op with depth tests on, is left
/// to the caller.
pub(crate) fn draw_states(shown: Stage, has: impl Fn(Capability) -> bool) -> Vec<S> {
    let mut states = RASTERIZATION_STATES.to_vec();
    let added = STAGE_STATES
        .iter()
        .filter(|(stage, _, _)| *stage == Stage::ALL || shown.intersects(*stage))
        .filter(|(_, _, needed)| needed.is_none_or(&has))
        .map(|(_, state, _)| *state);
    states.extend(added);
    states
}

/// Each create flag a caller may pass, the stages it's for, and the
/// feature it needs. Linking isn't among them: the linked constructor
/// sets it.
const CREATE_FLAGS: [(F, Stage, Option<Feature>); 6] = [
    (
        F::ALLOW_VARYING_SUBGROUP_SIZE,
        Stage::ALL,
        Some(Feature::SUBGROUP_SIZE_CONTROL),
    ),
    (
        F::REQUIRE_FULL_SUBGROUPS,
        Stage::from_raw(
            Stage::COMPUTE.as_raw() | Stage::TASK_EXT.as_raw() | Stage::MESH_EXT.as_raw(),
        ),
        Some(Feature::COMPUTE_FULL_SUBGROUPS),
    ),
    (F::NO_TASK_SHADER, Stage::MESH_EXT, None),
    (F::DISPATCH_BASE, Stage::COMPUTE, None),
    (
        F::FRAGMENT_SHADING_RATE_ATTACHMENT,
        Stage::FRAGMENT,
        Some(Feature::ATTACHMENT_FRAGMENT_SHADING_RATE),
    ),
    (
        F::FRAGMENT_DENSITY_MAP_ATTACHMENT,
        Stage::FRAGMENT,
        Some(Feature::FRAGMENT_DENSITY_MAP),
    ),
];

/// Checks each of `flags` is one a caller may pass, for `stage`, with its
/// feature on.
pub(crate) fn check_create_flags(
    stage: Stage,
    flags: F,
    has: impl Fn(Capability) -> bool,
) -> Result<(), PipelineError> {
    let known = CREATE_FLAGS
        .iter()
        .fold(F::empty(), |known, (flag, _, _)| known | *flag);
    if !known.contains(flags) {
        return Err(PipelineError::Invalid(
            "unknown shader create flags; link with ShaderObject::linked",
        ));
    }
    for (_, stages, feature) in CREATE_FLAGS.iter().filter(|(f, _, _)| flags.contains(*f)) {
        if !stages.contains(stage) {
            return Err(PipelineError::Invalid(
                "a shader create flag is for another stage",
            ));
        }
        if let Some(feature) = feature
            && !has((*feature).into())
        {
            return Err(PipelineError::FeatureNotEnabled(feature.name()));
        }
    }
    Ok(())
}
