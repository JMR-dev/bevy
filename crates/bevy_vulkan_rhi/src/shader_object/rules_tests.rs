//! Unit tests for the shader object rules: which stage may follow which,
//! linking, the stages a draw needs bound, and the state it needs set.

use ash::vk::DynamicState as S;
use ash::vk::ShaderStageFlags as Stage;

use ash::vk::ShaderCreateFlagsEXT as F;

use super::rules::{
    check_create_flags, check_draw_stages, check_link, check_next_stage, draw_states,
    missing_stage_feature, required_stages, LinkEntry,
};
use crate::capabilities::capability::Capability;
use crate::pipeline::PipelineError;

fn none_on(_: Capability) -> bool {
    false
}

fn all_on(_: Capability) -> bool {
    true
}

#[test]
fn each_stage_names_only_the_stages_that_may_follow_it() {
    let allowed = [
        (
            Stage::VERTEX,
            Stage::TESSELLATION_CONTROL | Stage::GEOMETRY | Stage::FRAGMENT,
        ),
        (Stage::TESSELLATION_CONTROL, Stage::TESSELLATION_EVALUATION),
        (
            Stage::TESSELLATION_EVALUATION,
            Stage::GEOMETRY | Stage::FRAGMENT,
        ),
        (Stage::GEOMETRY, Stage::FRAGMENT),
        (Stage::TASK_EXT, Stage::MESH_EXT),
        (Stage::MESH_EXT, Stage::FRAGMENT),
        (Stage::FRAGMENT, Stage::empty()),
        (Stage::COMPUTE, Stage::empty()),
    ];
    for (stage, next) in allowed {
        assert_eq!(check_next_stage(stage, next), Ok(()), "{stage:?}");
        assert_eq!(check_next_stage(stage, Stage::empty()), Ok(()), "{stage:?}");
    }
    assert!(check_next_stage(Stage::VERTEX, Stage::COMPUTE).is_err());
    assert!(check_next_stage(Stage::FRAGMENT, Stage::FRAGMENT).is_err());
    assert!(check_next_stage(Stage::TASK_EXT, Stage::FRAGMENT).is_err());
}

#[test]
fn a_shader_object_has_exactly_one_known_stage() {
    assert!(check_next_stage(Stage::VERTEX | Stage::FRAGMENT, Stage::empty()).is_err());
    assert!(check_next_stage(Stage::empty(), Stage::empty()).is_err());
    assert!(check_next_stage(Stage::RAYGEN_KHR, Stage::empty()).is_err());
}

#[test]
fn stages_whose_feature_is_off_are_named() {
    assert_eq!(
        missing_stage_feature(Stage::VERTEX | Stage::FRAGMENT, none_on),
        None
    );
    assert_eq!(missing_stage_feature(Stage::COMPUTE, none_on), None);
    let cases = [
        (Stage::TESSELLATION_CONTROL, "tessellationShader"),
        (Stage::TESSELLATION_EVALUATION, "tessellationShader"),
        (Stage::GEOMETRY, "geometryShader"),
        (Stage::TASK_EXT, "taskShader"),
        (Stage::MESH_EXT, "meshShader"),
    ];
    for (stage, feature) in cases {
        assert_eq!(
            missing_stage_feature(Stage::VERTEX | stage, none_on),
            Some(feature)
        );
        assert_eq!(missing_stage_feature(stage, all_on), None);
    }
}

/// A SPIR-V shader followed by nothing.
fn entry(stage: Stage) -> LinkEntry {
    LinkEntry {
        stage,
        next_stage: Stage::empty(),
        flags: F::empty(),
        binary: false,
    }
}

/// The same, followed by `next_stage`.
fn followed(stage: Stage, next_stage: Stage) -> LinkEntry {
    LinkEntry {
        next_stage,
        ..entry(stage)
    }
}

#[test]
fn linked_shaders_have_one_graphics_stage_each_and_one_code_type() {
    let pair = [
        followed(Stage::VERTEX, Stage::FRAGMENT),
        entry(Stage::FRAGMENT),
    ];
    assert_eq!(check_link(&pair), Ok(()));
    let mesh = [
        followed(Stage::TASK_EXT, Stage::MESH_EXT),
        followed(Stage::MESH_EXT, Stage::FRAGMENT),
        entry(Stage::FRAGMENT),
    ];
    assert_eq!(check_link(&mesh), Ok(()));

    let refusals: [&[LinkEntry]; 5] = [
        &[],
        &[entry(Stage::VERTEX), entry(Stage::VERTEX)],
        &[entry(Stage::COMPUTE), entry(Stage::FRAGMENT)],
        &[entry(Stage::VERTEX), entry(Stage::MESH_EXT)],
        &[
            followed(Stage::VERTEX, Stage::FRAGMENT),
            LinkEntry {
                binary: true,
                ..entry(Stage::FRAGMENT)
            },
        ],
    ];
    for entries in refusals {
        assert!(
            matches!(check_link(entries), Err(PipelineError::Invalid(_))),
            "{entries:?}"
        );
    }
}

#[test]
fn linked_shaders_name_the_next_linked_stage() {
    let (vertex, geometry, fragment) = (Stage::VERTEX, Stage::GEOMETRY, Stage::FRAGMENT);
    let (control, evaluation) = (Stage::TESSELLATION_CONTROL, Stage::TESSELLATION_EVALUATION);
    let accepted: [&[LinkEntry]; 4] = [
        &[
            followed(vertex, control),
            followed(control, evaluation),
            followed(evaluation, geometry),
            followed(geometry, fragment),
            entry(fragment),
        ],
        // The order they are given in doesn't matter.
        &[entry(fragment), followed(vertex, fragment)],
        // The last one may be followed by anything that isn't linked.
        &[followed(vertex, geometry), followed(geometry, fragment)],
        &[followed(vertex, geometry | fragment)],
    ];
    for entries in accepted {
        assert_eq!(check_link(entries), Ok(()), "{entries:?}");
    }
    let refused: [&[LinkEntry]; 4] = [
        &[entry(vertex), entry(fragment)],
        &[followed(vertex, geometry | fragment), entry(fragment)],
        &[
            followed(vertex, fragment),
            followed(geometry, fragment),
            entry(fragment),
        ],
        &[entry(Stage::TASK_EXT), entry(Stage::MESH_EXT)],
    ];
    for entries in refused {
        assert_eq!(
            check_link(entries),
            Err(PipelineError::Invalid(
                "a linked shader's next stage must be the next linked shader's"
            )),
            "{entries:?}"
        );
    }
}

#[test]
fn mesh_shaders_linked_to_a_task_shader_expect_one() {
    let mesh = LinkEntry {
        flags: F::NO_TASK_SHADER,
        ..entry(Stage::MESH_EXT)
    };
    assert_eq!(check_link(&[mesh]), Ok(()));
    let task = followed(Stage::TASK_EXT, Stage::MESH_EXT);
    assert_eq!(check_link(&[task, entry(Stage::MESH_EXT)]), Ok(()));
    assert_eq!(
        check_link(&[task, mesh]),
        Err(PipelineError::Invalid(
            "NO_TASK_SHADER is set beside a linked task shader"
        ))
    );
}

#[test]
fn draws_need_a_binding_for_every_stage_the_device_enables() {
    assert_eq!(required_stages(none_on), Stage::VERTEX | Stage::FRAGMENT);
    assert_eq!(
        required_stages(all_on),
        Stage::VERTEX
            | Stage::TESSELLATION_CONTROL
            | Stage::TESSELLATION_EVALUATION
            | Stage::GEOMETRY
            | Stage::FRAGMENT
            | Stage::TASK_EXT
            | Stage::MESH_EXT
    );
}

#[test]
fn draws_need_a_vertex_shader_and_no_mesh_shading() {
    let required = Stage::VERTEX | Stage::FRAGMENT | Stage::TASK_EXT | Stage::MESH_EXT;
    let shown = Stage::VERTEX | Stage::FRAGMENT;
    assert_eq!(check_draw_stages(required, shown, required), Ok(()));
    // A null fragment shader is allowed.
    assert_eq!(check_draw_stages(required, Stage::VERTEX, required), Ok(()));
    assert!(check_draw_stages(shown, shown, required).is_err());
    assert!(check_draw_stages(required, Stage::FRAGMENT, required).is_err());
    assert!(check_draw_stages(required, shown | Stage::MESH_EXT, required).is_err());
}

#[test]
fn a_draw_needs_the_state_its_bound_stages_read() {
    let vertex_only = draw_states(Stage::VERTEX, none_on);
    for state in [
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
        S::PRIMITIVE_TOPOLOGY,
        S::PRIMITIVE_RESTART_ENABLE,
        S::VERTEX_INPUT_EXT,
    ] {
        assert!(vertex_only.contains(&state), "{state:?}");
    }
    assert!(!vertex_only.contains(&S::COLOR_BLEND_ENABLE_EXT));
    assert!(!vertex_only.contains(&S::DEPTH_BOUNDS_TEST_ENABLE));

    let with_fragment = draw_states(Stage::VERTEX | Stage::FRAGMENT, none_on);
    assert!(with_fragment.contains(&S::COLOR_BLEND_ENABLE_EXT));
    assert!(with_fragment.contains(&S::COLOR_WRITE_MASK_EXT));
    assert!(!with_fragment.contains(&S::LOGIC_OP_ENABLE_EXT));

    let mesh = draw_states(Stage::MESH_EXT | Stage::FRAGMENT, none_on);
    assert!(!mesh.contains(&S::VERTEX_INPUT_EXT));
    assert!(!mesh.contains(&S::PRIMITIVE_TOPOLOGY));
}

#[test]
fn enabled_features_and_tessellation_add_the_state_they_read() {
    let stages = Stage::VERTEX
        | Stage::TESSELLATION_CONTROL
        | Stage::TESSELLATION_EVALUATION
        | Stage::FRAGMENT;
    let states = draw_states(stages, all_on);
    for state in [
        S::PATCH_CONTROL_POINTS_EXT,
        S::TESSELLATION_DOMAIN_ORIGIN_EXT,
        S::DEPTH_BOUNDS_TEST_ENABLE,
        S::DEPTH_CLAMP_ENABLE_EXT,
        S::ALPHA_TO_ONE_ENABLE_EXT,
        S::LOGIC_OP_ENABLE_EXT,
        S::COLOR_WRITE_ENABLE_EXT,
    ] {
        assert!(states.contains(&state), "{state:?}");
    }
    let mut sorted = states.clone();
    sorted.sort_by_key(|state| state.as_raw());
    sorted.dedup();
    assert_eq!(sorted.len(), states.len(), "no state is listed twice");
}

#[test]
fn each_feature_or_extension_adds_the_state_it_brings() {
    let stages = Stage::VERTEX | Stage::GEOMETRY | Stage::FRAGMENT;
    let added = [
        ("depthClipEnable", S::DEPTH_CLIP_ENABLE_EXT),
        ("depthClipControl", S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT),
        ("geometryStreams", S::RASTERIZATION_STREAM_EXT),
        ("VK_EXT_provoking_vertex", S::PROVOKING_VERTEX_MODE_EXT),
        (
            "attachmentFeedbackLoopDynamicState",
            S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
        ),
        (
            "VK_EXT_conservative_rasterization",
            S::CONSERVATIVE_RASTERIZATION_MODE_EXT,
        ),
        ("VK_EXT_sample_locations", S::SAMPLE_LOCATIONS_ENABLE_EXT),
        ("VK_EXT_discard_rectangles", S::DISCARD_RECTANGLE_ENABLE_EXT),
        ("pipelineFragmentShadingRate", S::FRAGMENT_SHADING_RATE_KHR),
        ("exclusiveScissor", S::EXCLUSIVE_SCISSOR_ENABLE_NV),
        (
            "VK_NV_clip_space_w_scaling",
            S::VIEWPORT_W_SCALING_ENABLE_NV,
        ),
        ("VK_NV_viewport_swizzle", S::VIEWPORT_SWIZZLE_NV),
        (
            "VK_NV_fragment_coverage_to_color",
            S::COVERAGE_TO_COLOR_ENABLE_NV,
        ),
        (
            "VK_NV_framebuffer_mixed_samples",
            S::COVERAGE_MODULATION_MODE_NV,
        ),
        (
            "representativeFragmentTest",
            S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV,
        ),
        ("coverageReductionMode", S::COVERAGE_REDUCTION_MODE_NV),
    ];
    let without = draw_states(stages, none_on);
    for (name, state) in added {
        let mut expected = without.clone();
        expected.push(state);
        let states = draw_states(stages, |on| on.name() == name);
        assert_eq!(states, expected, "{name}");
    }
    let mut expected = without.clone();
    expected.extend([
        S::SHADING_RATE_IMAGE_ENABLE_NV,
        S::VIEWPORT_COARSE_SAMPLE_ORDER_NV,
    ]);
    let rate_image = draw_states(stages, |on| on.name() == "shadingRateImage");
    assert_eq!(rate_image, expected);
    let meshes = draw_states(Stage::MESH_EXT, all_on);
    assert!(!meshes.contains(&S::RASTERIZATION_STREAM_EXT));
    assert!(!meshes.contains(&S::PROVOKING_VERTEX_MODE_EXT));
    assert!(!meshes.contains(&S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT));
}

#[test]
fn create_flags_need_exactly_the_feature_vulkan_names() {
    let needs = [
        (
            Stage::COMPUTE,
            F::ALLOW_VARYING_SUBGROUP_SIZE,
            "subgroupSizeControl",
        ),
        (
            Stage::COMPUTE,
            F::REQUIRE_FULL_SUBGROUPS,
            "computeFullSubgroups",
        ),
        (
            Stage::FRAGMENT,
            F::FRAGMENT_SHADING_RATE_ATTACHMENT,
            "attachmentFragmentShadingRate",
        ),
        (
            Stage::FRAGMENT,
            F::FRAGMENT_DENSITY_MAP_ATTACHMENT,
            "fragmentDensityMap",
        ),
    ];
    for (stage, flags, feature) in needs {
        assert_eq!(
            check_create_flags(stage, flags, |on| on.name() == feature),
            Ok(()),
            "with only {feature}"
        );
        assert_eq!(
            check_create_flags(stage, flags, |on| on.name() != feature),
            Err(PipelineError::FeatureNotEnabled(feature)),
            "with all but {feature}"
        );
    }
}

#[test]
fn create_flags_need_their_stage_and_feature() {
    let allowed = [
        (Stage::COMPUTE, F::empty()),
        (Stage::FRAGMENT, F::ALLOW_VARYING_SUBGROUP_SIZE),
        (Stage::COMPUTE, F::REQUIRE_FULL_SUBGROUPS | F::DISPATCH_BASE),
        (
            Stage::MESH_EXT,
            F::NO_TASK_SHADER | F::REQUIRE_FULL_SUBGROUPS,
        ),
        (Stage::FRAGMENT, F::FRAGMENT_SHADING_RATE_ATTACHMENT),
        (Stage::FRAGMENT, F::FRAGMENT_DENSITY_MAP_ATTACHMENT),
    ];
    for (stage, flags) in allowed {
        assert_eq!(
            check_create_flags(stage, flags, all_on),
            Ok(()),
            "{flags:?}"
        );
    }
    let wrong_stage = [
        (Stage::VERTEX, F::NO_TASK_SHADER),
        (Stage::FRAGMENT, F::DISPATCH_BASE),
        (Stage::VERTEX, F::REQUIRE_FULL_SUBGROUPS),
        (Stage::COMPUTE, F::FRAGMENT_DENSITY_MAP_ATTACHMENT),
    ];
    for (stage, flags) in wrong_stage {
        assert!(
            matches!(
                check_create_flags(stage, flags, all_on),
                Err(PipelineError::Invalid(_))
            ),
            "{flags:?}"
        );
    }
    // Linking goes through the linked constructor, not a flag.
    assert!(check_create_flags(Stage::VERTEX, F::LINK_STAGE, all_on).is_err());
    assert!(check_create_flags(Stage::VERTEX, F::from_raw(1 << 30), all_on).is_err());
}
