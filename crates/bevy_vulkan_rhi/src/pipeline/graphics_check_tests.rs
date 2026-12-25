//! Unit tests for graphics pipeline checks.

use ash::vk;

use super::graphics_check::{check_part_state, check_state, GraphicsLimits};
use super::{
    Blend, BlendComponent, ColorTarget, DepthBias, GraphicsState, MultiviewLimits, PipelineError,
    ShaderStage, Targets,
};
use crate::pipeline::test_modules::empty_stage;

const VERTEX: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;
const COLOR: [ColorTarget; 1] = [ColorTarget {
    format: vk::Format::R8G8B8A8_UNORM,
    blend: None,
    write_mask: vk::ColorComponentFlags::RGBA,
}];

fn stages() -> [ShaderStage<'static>; 2] {
    [empty_stage(VERTEX), empty_stage(FRAGMENT)]
}

pub(super) fn targets() -> Targets<'static> {
    Targets {
        colors: &COLOR,
        ..Targets::default()
    }
}

pub(super) fn limits() -> GraphicsLimits {
    GraphicsLimits {
        features: vk::PhysicalDeviceFeatures::default(),
        multiview: false,
        multiview_limits: MultiviewLimits {
            max_views: 6,
            ..MultiviewLimits::default()
        },
        list_restart: false,
        patch_list_restart: false,
        unrestricted_depth: false,
        max_color_attachments: 8,
        max_vertex_input_bindings: 16,
        max_vertex_input_attributes: 16,
        max_vertex_input_attribute_offset: 2047,
        max_vertex_input_binding_stride: 2048,
        max_viewports: 16,
        mesh_shader: false,
        task_shader: false,
        shading_rate: Default::default(),
        enum_rates: Default::default(),
        image_rates: Default::default(),
        max_tessellation_patch_size: 0,
        dynamic: Default::default(),
        viewport_extras: Default::default(),
    }
}

fn refused(state: &GraphicsState<'_>, limits: &GraphicsLimits) -> PipelineError {
    check_state(state, limits).expect_err("the state should be refused")
}

#[test]
fn defaults_pass() {
    let stages = stages();
    assert_eq!(
        check_state(&GraphicsState::new(&stages, targets()), &limits()),
        Ok(())
    );
}

#[test]
fn stages_need_one_vertex_shader_and_no_repeats() {
    let fragment_only = [empty_stage(FRAGMENT)];
    assert!(matches!(
        refused(&GraphicsState::new(&fragment_only, targets()), &limits()),
        PipelineError::Invalid(_)
    ));
    let twice = [empty_stage(VERTEX), empty_stage(VERTEX)];
    assert!(matches!(
        refused(&GraphicsState::new(&twice, targets()), &limits()),
        PipelineError::Invalid(_)
    ));
    let compute = [
        empty_stage(VERTEX),
        empty_stage(vk::ShaderStageFlags::COMPUTE),
    ];
    assert!(matches!(
        refused(&GraphicsState::new(&compute, targets()), &limits()),
        PipelineError::Invalid(_)
    ));
    let tessellation = [
        empty_stage(VERTEX),
        empty_stage(vk::ShaderStageFlags::TESSELLATION_CONTROL),
    ];
    assert!(matches!(
        refused(&GraphicsState::new(&tessellation, targets()), &limits()),
        PipelineError::Invalid(_)
    ));
}

#[test]
fn extra_shader_groups_have_no_repeated_stage() {
    let stages = stages();
    let twice = [
        empty_stage(VERTEX),
        empty_stage(FRAGMENT),
        empty_stage(FRAGMENT),
    ];
    let once = [&stages[..]];
    let mut state = GraphicsState::new(&stages, targets());
    state.shader_groups = &once;
    assert_eq!(check_state(&state, &limits()), Ok(()));
    let repeated = [&stages[..], &twice[..]];
    state.shader_groups = &repeated;
    assert_eq!(
        check_state(&state, &limits()),
        Err(PipelineError::Invalid("a stage appears twice"))
    );
}

#[test]
fn geometry_shaders_need_their_feature() {
    let with_geometry = [
        empty_stage(VERTEX),
        empty_stage(vk::ShaderStageFlags::GEOMETRY),
    ];
    let state = GraphicsState::new(&with_geometry, targets());
    assert_eq!(
        refused(&state, &limits()),
        PipelineError::FeatureNotEnabled("geometryShader")
    );
    let mut enabled = limits();
    enabled.features.geometry_shader = vk::TRUE;
    assert_eq!(check_state(&state, &enabled), Ok(()));
}

#[test]
fn vertex_attributes_name_declared_bindings_once() {
    let stages = stages();
    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: 16,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let attribute = |location, binding, offset| vk::VertexInputAttributeDescription {
        location,
        binding,
        format: vk::Format::R32G32B32A32_SFLOAT,
        offset,
    };
    let mut state = GraphicsState::new(&stages, targets());
    let good = [attribute(0, 0, 0), attribute(1, 0, 0)];
    state.vertex_input.bindings = &bindings;
    state.vertex_input.attributes = &good;
    assert_eq!(check_state(&state, &limits()), Ok(()));

    let cases: [&[vk::VertexInputAttributeDescription]; 3] = [
        &[attribute(0, 1, 0)],
        &[attribute(0, 0, 0), attribute(0, 0, 4)],
        &[attribute(16, 0, 0)],
    ];
    for attributes in cases {
        state.vertex_input.attributes = attributes;
        assert!(
            matches!(
                refused(&state, &limits()),
                PipelineError::Invalid(_) | PipelineError::Limit { .. }
            ),
            "{attributes:?}"
        );
    }
    let doubled = [bindings[0], bindings[0]];
    state.vertex_input = super::VertexInput {
        bindings: &doubled,
        attributes: &good,
    };
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Invalid(_)
    ));
    let wide = [vk::VertexInputBindingDescription {
        stride: 4096,
        ..bindings[0]
    }];
    state.vertex_input.bindings = &wide;
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Limit {
            what: "maxVertexInputBindingStride",
            ..
        }
    ));
}

#[test]
fn optional_states_need_their_features() {
    let stages = stages();
    let base = GraphicsState::new(&stages, targets());
    let mut cases: Vec<(&str, GraphicsState<'_>)> = Vec::new();
    let mut state = base;
    state.rasterization.depth_clamp = true;
    cases.push(("depthClamp", state));
    state = base;
    state.rasterization.depth_bias = Some(DepthBias {
        constant: 1.0,
        clamp: 0.5,
        slope: 0.0,
    });
    cases.push(("depthBiasClamp", state));
    state = base;
    state.rasterization.line_width = 2.0;
    cases.push(("wideLines", state));
    state = base;
    state.multisample.min_sample_shading = Some(0.5);
    cases.push(("sampleRateShading", state));
    state = base;
    state.multisample.alpha_to_one = true;
    cases.push(("alphaToOne", state));
    state = base;
    state.depth_stencil.depth_bounds = Some((0.0, 1.0));
    cases.push(("depthBounds", state));
    state = base;
    state.targets.logic_op = Some(vk::LogicOp::XOR);
    cases.push(("logicOp", state));
    state = base;
    state.viewport_count = 2;
    cases.push(("multiViewport", state));
    state = base;
    state.targets.view_mask = 0b11;
    cases.push(("multiview", state));
    for (feature, state) in cases {
        assert_eq!(
            refused(&state, &limits()),
            PipelineError::FeatureNotEnabled(feature)
        );
    }
}

/// Vulkan ignores the pipeline's values for these then, and recording checks
/// the ones it sets.
#[test]
fn values_left_to_recording_need_no_features() {
    let stages = stages();
    let mut wide = GraphicsState::new(&stages, targets());
    wide.rasterization.line_width = 2.0;
    let mut clamped = GraphicsState::new(&stages, targets());
    clamped.rasterization.depth_bias = Some(DepthBias {
        constant: 1.0,
        clamp: 0.5,
        slope: 0.0,
    });
    let width = [vk::DynamicState::LINE_WIDTH];
    let bias = [vk::DynamicState::DEPTH_BIAS];
    for (mut state, own, other, feature) in [
        (wide, &width, &bias, "wideLines"),
        (clamped, &bias, &width, "depthBiasClamp"),
    ] {
        state.dynamic_states = own;
        assert_eq!(check_state(&state, &limits()), Ok(()), "{feature}");
        state.dynamic_states = other;
        assert_eq!(
            refused(&state, &limits()),
            PipelineError::FeatureNotEnabled(feature)
        );
    }
}

#[test]
fn several_exclusive_scissors_need_multi_viewport() {
    let stages = stages();
    let mut state = GraphicsState::new(&stages, targets());
    let mut limits = limits();
    limits.viewport_extras.exclusive_scissor = true;
    limits.viewport_extras.max_viewports = 16;
    state.viewport_extras.exclusive_scissors = Some(
        &[vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: 1,
                height: 1,
            },
        }; 2],
    );
    assert_eq!(
        check_state(&state, &limits),
        Err(PipelineError::FeatureNotEnabled("multiViewport"))
    );
    limits.features.multi_viewport = vk::TRUE;
    assert_eq!(check_state(&state, &limits), Ok(()));
}

#[test]
fn every_feature_enabled_accepts_the_optional_states() {
    let stages = stages();
    let mut state = GraphicsState::new(&stages, targets());
    state.rasterization.line_width = 2.0;
    state.multisample.min_sample_shading = Some(0.5);
    state.viewport_count = 2;
    state.targets.view_mask = 1;
    let mut enabled = limits();
    enabled.features = vk::PhysicalDeviceFeatures::default()
        .wide_lines(true)
        .sample_rate_shading(true)
        .multi_viewport(true);
    enabled.multiview = true;
    assert_eq!(check_state(&state, &enabled), Ok(()));
}

#[test]
fn different_blends_per_target_need_independent_blend() {
    let stages = stages();
    let add = BlendComponent {
        src: vk::BlendFactor::ONE,
        dst: vk::BlendFactor::ONE,
        op: vk::BlendOp::ADD,
    };
    let blended = ColorTarget {
        blend: Some(Blend {
            color: add,
            alpha: add,
        }),
        ..COLOR[0]
    };
    let colors = [COLOR[0], blended];
    let state = GraphicsState::new(
        &stages,
        Targets {
            colors: &colors,
            ..Targets::default()
        },
    );
    assert_eq!(
        refused(&state, &limits()),
        PipelineError::FeatureNotEnabled("independentBlend")
    );
    let same = [blended, blended];
    let state = GraphicsState::new(
        &stages,
        Targets {
            colors: &same,
            ..Targets::default()
        },
    );
    assert_eq!(check_state(&state, &limits()), Ok(()));
}

#[test]
fn multisample_needs_one_sample_count_and_a_shading_fraction() {
    let stages = stages();
    let mut state = GraphicsState::new(&stages, targets());
    state.multisample.samples = vk::SampleCountFlags::TYPE_4 | vk::SampleCountFlags::TYPE_8;
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Invalid(_)
    ));
    state.multisample.samples = vk::SampleCountFlags::from_raw(0x80);
    assert_eq!(
        refused(&state, &limits()),
        PipelineError::Invalid("a pipeline has one sample count, of at most 64")
    );
    state.multisample.samples = vk::SampleCountFlags::TYPE_4;
    state.multisample.min_sample_shading = Some(1.5);
    let mut enabled = limits();
    enabled.features.sample_rate_shading = vk::TRUE;
    assert!(matches!(
        refused(&state, &enabled),
        PipelineError::Invalid(_)
    ));
}

#[test]
fn attachment_formats_match_their_aspects() {
    let stages = stages();
    let mut state = GraphicsState::new(&stages, targets());
    state.targets.depth_format = vk::Format::D24_UNORM_S8_UINT;
    state.targets.stencil_format = vk::Format::D24_UNORM_S8_UINT;
    assert_eq!(check_state(&state, &limits()), Ok(()));
    state.targets.stencil_format = vk::Format::S8_UINT;
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Invalid(_)
    ));
    state.targets.stencil_format = vk::Format::UNDEFINED;
    state.targets.depth_format = vk::Format::R8G8B8A8_UNORM;
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Invalid(_)
    ));
    state.targets.depth_format = vk::Format::UNDEFINED;
    let many = [COLOR[0]; 9];
    state.targets.colors = &many;
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Limit {
            what: "maxColorAttachments",
            ..
        }
    ));
}

#[test]
fn libraries_of_fragment_shaders_need_a_fragment_stage() {
    use vk::GraphicsPipelineLibraryFlagsEXT as P;
    let vertex = [empty_stage(VERTEX)];
    let state = GraphicsState::new(&vertex, targets());
    let missing = PipelineError::Invalid("a library of fragment shaders needs a fragment stage");
    let refused = [
        P::FRAGMENT_SHADER,
        P::FRAGMENT_SHADER | P::FRAGMENT_OUTPUT_INTERFACE,
    ];
    for parts in refused {
        assert_eq!(
            check_part_state(&state, &limits(), parts),
            Err(missing),
            "{parts:?}"
        );
    }
    let fine = [
        P::PRE_RASTERIZATION_SHADERS | P::FRAGMENT_SHADER,
        P::VERTEX_INPUT_INTERFACE,
        P::FRAGMENT_OUTPUT_INTERFACE,
    ];
    for parts in fine {
        assert_eq!(check_part_state(&state, &limits(), parts), Ok(()));
    }
}

#[test]
fn libraries_without_pre_rasterization_need_no_vertex_stage() {
    use vk::GraphicsPipelineLibraryFlagsEXT as P;
    let fragment = [empty_stage(FRAGMENT)];
    let state = GraphicsState::new(&fragment, targets());
    let parts = P::FRAGMENT_SHADER | P::FRAGMENT_OUTPUT_INTERFACE;
    assert_eq!(check_part_state(&state, &limits(), parts), Ok(()));
    assert!(matches!(
        check_part_state(&state, &limits(), P::PRE_RASTERIZATION_SHADERS),
        Err(PipelineError::Invalid(_))
    ));
    assert!(matches!(
        refused(&state, &limits()),
        PipelineError::Invalid(_)
    ));
}
