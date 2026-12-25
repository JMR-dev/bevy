//! Tests for the polygon modes and blend operations pipelines fix.

use ash::vk;
use ash::vk::BlendOp as Op;

use super::graphics_check_tests::targets;
use super::mode_rules::{check_modes, is_basic_blend};
use super::test_modules::empty_stage;
use super::triangle_scene::TriangleScene;
use super::{Blend, BlendComponent, ColorTarget, GraphicsState, PipelineError, Targets, ALL_PARTS};
use crate::capabilities::capability::Capability;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{test_device, test_device_offering};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;
type AdvancedLimits = vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT<'static>;

const NEEDS_ADVANCED: PipelineError =
    PipelineError::NeedsExtension("VK_EXT_blend_operation_advanced");
const UNKNOWN_BLEND: PipelineError = PipelineError::Invalid("unknown blend operation");
const UNKNOWN_MODE: PipelineError = PipelineError::Invalid("unknown polygon mode");

const fn component(op: Op) -> BlendComponent {
    BlendComponent {
        src: vk::BlendFactor::ONE,
        dst: vk::BlendFactor::ZERO,
        op,
    }
}

const fn blended(color: Op, alpha: Op) -> ColorTarget {
    ColorTarget {
        format: vk::Format::R8G8B8A8_UNORM,
        blend: Some(Blend {
            color: component(color),
            alpha: component(alpha),
        }),
        write_mask: vk::ColorComponentFlags::RGBA,
    }
}

const MULTIPLIED: [ColorTarget; 1] = [blended(Op::MULTIPLY_EXT, Op::MULTIPLY_EXT)];

/// A device that takes only the common operations, one for all targets.
fn least() -> AdvancedLimits {
    AdvancedLimits::default().advanced_blend_max_color_attachments(2)
}

/// What the check says of a whole pipeline blending into `colors`.
fn check_blends(
    colors: &[ColorTarget],
    advanced: Option<&AdvancedLimits>,
) -> Result<(), PipelineError> {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let targets = Targets {
        colors,
        ..Targets::default()
    };
    let state = GraphicsState::new(&stages, targets);
    check_modes(&state, ALL_PARTS, |_| false, advanced)
}

#[test]
fn polygon_modes_need_their_feature_or_extension() {
    use vk::PolygonMode as Mode;
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let solid = PipelineError::FeatureNotEnabled("fillModeNonSolid");
    let rectangle = PipelineError::NeedsExtension("VK_NV_fill_rectangle");
    let unknown = Mode::from_raw(77);
    let cases = [
        (Mode::FILL, "", Ok(())),
        (Mode::LINE, "VK_NV_fill_rectangle", Err(solid)),
        (Mode::POINT, "VK_NV_fill_rectangle", Err(solid)),
        (Mode::LINE, "fillModeNonSolid", Ok(())),
        (Mode::POINT, "fillModeNonSolid", Ok(())),
        (Mode::FILL_RECTANGLE_NV, "fillModeNonSolid", Err(rectangle)),
        (Mode::FILL_RECTANGLE_NV, "VK_NV_fill_rectangle", Ok(())),
        (unknown, "fillModeNonSolid", Err(UNKNOWN_MODE)),
    ];
    for (mode, enabled, expected) in cases {
        let mut state = GraphicsState::new(&stages, targets());
        state.rasterization.polygon_mode = mode;
        let has = |needed: Capability| needed.name() == enabled;
        let checked = check_modes(&state, ALL_PARTS, has, None);
        assert_eq!(checked, expected, "{mode:?} with {enabled:?} on");
    }
}

#[test]
fn advanced_blend_operations_need_their_extension() {
    let past_the_last = Op::from_raw(Op::BLUE_EXT.as_raw() + 1);
    let cases = [
        (blended(Op::ADD, Op::MAX), Ok(())),
        (MULTIPLIED[0], Err(NEEDS_ADVANCED)),
        (blended(Op::ADD, Op::ZERO_EXT), Err(NEEDS_ADVANCED)),
        (blended(Op::from_raw(5), Op::ADD), Err(UNKNOWN_BLEND)),
        (blended(Op::ADD, Op::from_raw(-1)), Err(UNKNOWN_BLEND)),
        (blended(past_the_last, past_the_last), Err(UNKNOWN_BLEND)),
    ];
    for (target, expected) in cases {
        assert_eq!(check_blends(&[target], None), expected, "{target:?}");
    }
    assert_eq!(check_blends(&MULTIPLIED, Some(&least())), Ok(()));
}

#[test]
fn only_basic_operations_go_in_a_blend_equation() {
    for op in [Op::ADD, Op::SUBTRACT, Op::MIN, Op::MAX] {
        assert!(is_basic_blend(op), "{op:?}");
    }
    for op in [Op::from_raw(-1), Op::from_raw(5), Op::ZERO_EXT] {
        assert!(!is_basic_blend(op), "{op:?}");
    }
}

#[test]
fn blends_are_checked_only_where_the_pipeline_fixes_them() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let targets = Targets {
        colors: &MULTIPLIED,
        ..Targets::default()
    };
    let mut state = GraphicsState::new(&stages, targets);
    let check = |state: &GraphicsState<'_>, parts| check_modes(state, parts, |_| false, None);
    let output = Parts::FRAGMENT_OUTPUT_INTERFACE;
    assert_eq!(check(&state, output), Err(NEEDS_ADVANCED));
    assert_eq!(check(&state, ALL_PARTS & !output), Ok(()));
    state.dynamic_states = &[vk::DynamicState::COLOR_BLEND_EQUATION_EXT];
    assert_eq!(check(&state, output), Ok(()));
}

#[test]
fn advanced_blends_stay_within_what_the_device_supports() {
    let multiplied = MULTIPLIED[0];
    let unblended = ColorTarget::new(multiplied.format);
    let screened = blended(Op::SCREEN_EXT, Op::SCREEN_EXT);
    let inverted = [blended(Op::INVERT_EXT, Op::INVERT_EXT)];
    let mixed = Err(PipelineError::Invalid(
        "advanced blending has one operation for color and alpha",
    ));
    let differing = Err(PipelineError::Invalid(
        "the device blends every target with the same advanced operation",
    ));
    let uncommon = Err(PipelineError::Invalid(
        "the device doesn't have that advanced blend operation",
    ));
    let too_many = Err(PipelineError::Limit {
        what: "advancedBlendMaxColorAttachments",
        value: 3,
        max: 2,
    });
    let independent = least().advanced_blend_independent_blend(true);
    let all_operations = least().advanced_blend_all_operations(true);
    let halves = [blended(Op::MULTIPLY_EXT, Op::ADD)];
    let cases: [(&[ColorTarget], AdvancedLimits, _); 9] = [
        (&[multiplied; 2], least(), Ok(())),
        (&[multiplied; 3], least(), too_many),
        (&halves, least(), mixed),
        (&[multiplied, screened], least(), differing),
        (&[multiplied, unblended], least(), differing),
        (&[multiplied, screened], independent, Ok(())),
        (&[multiplied, unblended], independent, Ok(())),
        (&inverted, least(), uncommon),
        (&inverted, all_operations, Ok(())),
    ];
    for (colors, limits, expected) in cases {
        let checked = check_blends(colors, Some(&limits));
        assert_eq!(checked, expected, "{colors:?} with {limits:?}");
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_modes_whose_extensions_are_off() {
    let Some(test) = test_device("pipelines_refuse_modes_whose_extensions_are_off") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let multiplied = scene.pipeline(&test, |state| state.targets.colors = &MULTIPLIED);
    let rectangles = scene.pipeline(&test, |state| {
        state.rasterization.polygon_mode = vk::PolygonMode::FILL_RECTANGLE_NV;
    });
    let expected = [
        (multiplied, "VK_EXT_blend_operation_advanced"),
        (rectangles, "VK_NV_fill_rectangle"),
    ];
    for (made, extension) in expected {
        assert!(
            matches!(
                &made,
                Err(VulkanError::Pipeline(PipelineError::NeedsExtension(name)))
                    if *name == extension
            ),
            "{made:?}"
        );
    }
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_blend_with_an_advanced_operation() {
    let request = DeviceRequest {
        extensions: vec![ash::ext::blend_operation_advanced::NAME],
        ..DeviceRequest::default()
    };
    let test_name = "pipelines_blend_with_an_advanced_operation";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |state| state.targets.colors = &MULTIPLIED);
    drop((pipeline.unwrap(), scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_fill_rectangles_without_non_solid_fills() {
    let request = DeviceRequest {
        extensions: vec![ash::nv::fill_rectangle::NAME],
        ..DeviceRequest::default()
    };
    let test_name = "pipelines_fill_rectangles_without_non_solid_fills";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |state| {
        state.rasterization.polygon_mode = vk::PolygonMode::FILL_RECTANGLE_NV;
    });
    drop((pipeline.unwrap(), scene));
    test.finish();
}
