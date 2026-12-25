//! Unit tests for which dynamic states a pipeline may declare.

use ash::vk::DynamicState as S;

use super::dynamic_rules::{check_dynamic_states, DynamicFeatures};
use super::PipelineError;

fn all() -> DynamicFeatures {
    DynamicFeatures::all()
}

#[test]
fn core_states_need_no_feature() {
    let core = [S::DEPTH_BIAS, S::CULL_MODE, S::STENCIL_OP, S::VIEWPORT];
    assert_eq!(
        check_dynamic_states(&core, &DynamicFeatures::default()),
        Ok(())
    );
}

#[test]
fn extension_states_need_their_features() {
    let none = DynamicFeatures::default();
    let cases = [
        (S::LOGIC_OP_EXT, "extendedDynamicState2LogicOp"),
        (
            S::PATCH_CONTROL_POINTS_EXT,
            "extendedDynamicState2PatchControlPoints",
        ),
        (S::VERTEX_INPUT_EXT, "vertexInputDynamicState"),
        (S::COLOR_WRITE_ENABLE_EXT, "colorWriteEnable"),
        (S::POLYGON_MODE_EXT, "extendedDynamicState3PolygonMode"),
        (
            S::COVERAGE_REDUCTION_MODE_NV,
            "extendedDynamicState3CoverageReductionMode",
        ),
    ];
    for (state, feature) in cases {
        assert_eq!(
            check_dynamic_states(&[state], &none),
            Err(PipelineError::FeatureNotEnabled(feature))
        );
        assert_eq!(check_dynamic_states(&[state], &all()), Ok(()));
    }
}

#[test]
fn unwrapped_states_are_refused() {
    assert!(matches!(
        check_dynamic_states(&[S::RAY_TRACING_PIPELINE_STACK_SIZE_KHR], &all()),
        Err(PipelineError::Invalid(_))
    ));
}

#[test]
fn counted_viewports_replace_fixed_ones_and_come_with_counted_scissors() {
    let counted = [S::VIEWPORT_WITH_COUNT, S::SCISSOR_WITH_COUNT];
    assert_eq!(check_dynamic_states(&counted, &all()), Ok(()));
    for states in [
        &[S::VIEWPORT_WITH_COUNT][..],
        &[S::VIEWPORT_WITH_COUNT, S::SCISSOR_WITH_COUNT, S::VIEWPORT],
        &[S::VIEWPORT_WITH_COUNT, S::SCISSOR_WITH_COUNT, S::SCISSOR],
    ] {
        assert!(
            matches!(
                check_dynamic_states(states, &all()),
                Err(PipelineError::Invalid(_))
            ),
            "{states:?}"
        );
    }
}

#[test]
fn vertex_input_replaces_dynamic_binding_strides() {
    let both = [S::VERTEX_INPUT_EXT, S::VERTEX_INPUT_BINDING_STRIDE];
    assert!(matches!(
        check_dynamic_states(&both, &all()),
        Err(PipelineError::Invalid(_))
    ));
    assert!(check_dynamic_states(&both[..1], &all()).is_ok());
}

#[test]
fn a_dynamic_conservative_mode_comes_with_its_overestimation_size() {
    let mode = S::CONSERVATIVE_RASTERIZATION_MODE_EXT;
    let size = S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT;
    let reason = "a dynamic conservative mode needs a dynamic overestimation size";
    assert_eq!(
        check_dynamic_states(&[mode], &all()),
        Err(PipelineError::Invalid(reason))
    );
    assert_eq!(check_dynamic_states(&[size], &all()), Ok(()));
    assert_eq!(check_dynamic_states(&[mode, size], &all()), Ok(()));
}

#[test]
fn line_stipple_needs_a_line_rasterization_extension() {
    let none = DynamicFeatures::default();
    assert_eq!(
        check_dynamic_states(&[S::LINE_STIPPLE_KHR], &none),
        Err(PipelineError::NeedsExtension("VK_KHR_line_rasterization"))
    );
    assert_eq!(check_dynamic_states(&[S::LINE_STIPPLE_KHR], &all()), Ok(()));
}

#[test]
fn vendor_states_need_their_extension_or_feature() {
    let none = DynamicFeatures::default();
    let extensions = [
        (S::SAMPLE_LOCATIONS_EXT, "VK_EXT_sample_locations"),
        (S::DISCARD_RECTANGLE_EXT, "VK_EXT_discard_rectangles"),
        (S::DISCARD_RECTANGLE_ENABLE_EXT, "VK_EXT_discard_rectangles"),
        (S::DISCARD_RECTANGLE_MODE_EXT, "VK_EXT_discard_rectangles"),
        (S::VIEWPORT_W_SCALING_NV, "VK_NV_clip_space_w_scaling"),
    ];
    for (state, extension) in extensions {
        assert_eq!(
            check_dynamic_states(&[state], &none),
            Err(PipelineError::NeedsExtension(extension))
        );
    }
    let features = [
        (S::EXCLUSIVE_SCISSOR_NV, "exclusiveScissor"),
        (S::EXCLUSIVE_SCISSOR_ENABLE_NV, "exclusiveScissor"),
        (
            S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
            "attachmentFeedbackLoopDynamicState",
        ),
    ];
    for (state, feature) in features {
        assert_eq!(
            check_dynamic_states(&[state], &none),
            Err(PipelineError::FeatureNotEnabled(feature))
        );
    }
    for (state, _) in extensions {
        assert_eq!(check_dynamic_states(&[state], &all()), Ok(()));
    }
    for (state, _) in features {
        assert_eq!(check_dynamic_states(&[state], &all()), Ok(()));
    }
}

#[test]
fn some_vendor_states_need_version_2_of_their_extension() {
    let first = all().with_versions(|_| 1);
    let discard = "version 2 of VK_EXT_discard_rectangles";
    for (state, needed) in [
        (S::DISCARD_RECTANGLE_ENABLE_EXT, discard),
        (S::DISCARD_RECTANGLE_MODE_EXT, discard),
        (
            S::EXCLUSIVE_SCISSOR_ENABLE_NV,
            "version 2 of VK_NV_scissor_exclusive",
        ),
    ] {
        assert_eq!(
            check_dynamic_states(&[state], &first),
            Err(PipelineError::NeedsExtension(needed))
        );
        let third = all().with_versions(|_| 3);
        assert_eq!(check_dynamic_states(&[state], &third), Ok(()));
    }
    let both = [S::DISCARD_RECTANGLE_EXT, S::EXCLUSIVE_SCISSOR_NV];
    assert_eq!(check_dynamic_states(&both, &first), Ok(()));
}
