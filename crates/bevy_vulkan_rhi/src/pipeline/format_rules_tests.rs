//! Tests for the formats graphics pipelines read and render to.

use ash::vk;
use ash::vk::FormatFeatureFlags2 as Features;

use super::format_rules::{check_formats, check_subpass_colors};
use super::test_modules::empty_stage;
use super::triangle_scene::{TriangleScene, ATTRIBUTES};
use super::{Blend, BlendComponent, ColorTarget, GraphicsState, PipelineError, Targets, ALL_PARTS};
use crate::error::VulkanError;
use crate::test_support::test_device;

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const INTEGER: vk::Format = vk::Format::R32G32B32A32_UINT;
const BC1: vk::Format = vk::Format::BC1_RGB_UNORM_BLOCK;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const SHARED_EXPONENT: vk::Format = vk::Format::E5B9G9R9_UFLOAT_PACK32;

const ATTACH: &str = "a color target's format can't be a color attachment";
const BLENDED: &str = "a color target's format can't be blended";
const VERTICES: &str = "a vertex attribute's format can't be read from vertex buffers";
const DEPTH_STENCIL: &str = "the depth or stencil format can't be an attachment";

const ADD: BlendComponent = BlendComponent {
    src: vk::BlendFactor::ONE,
    dst: vk::BlendFactor::ONE,
    op: vk::BlendOp::ADD,
};
const ADDED: Option<Blend> = Some(Blend {
    color: ADD,
    alpha: ADD,
});
/// The triangle's position, as compressed blocks.
const BC1_ATTRIBUTES: [vk::VertexInputAttributeDescription; 2] = [
    vk::VertexInputAttributeDescription {
        format: BC1,
        ..ATTRIBUTES[0]
    },
    ATTRIBUTES[1],
];

/// What a usual device does with the formats above.
fn features(format: vk::Format) -> Features {
    match format {
        RGBA8 => {
            Features::COLOR_ATTACHMENT | Features::COLOR_ATTACHMENT_BLEND | Features::VERTEX_BUFFER
        }
        INTEGER => Features::COLOR_ATTACHMENT | Features::VERTEX_BUFFER,
        SHARED_EXPONENT => Features::COLOR_ATTACHMENT,
        DEPTH => Features::DEPTH_STENCIL_ATTACHMENT,
        _ => Features::empty(),
    }
}

/// Why `state` is refused, if it is.
fn refusal(state: &GraphicsState<'_>, parts: Parts, dynamic_rendering: bool) -> Option<String> {
    check_formats(state, parts, dynamic_rendering, |f| Ok(features(f)))
        .err()
        .map(|error| error.to_string())
}

#[test]
fn targets_are_formats_their_attachments_take() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let color = |format, blend| ColorTarget {
        blend,
        ..ColorTarget::new(format)
    };
    let cases = [
        (color(RGBA8, ADDED), None),
        (color(INTEGER, None), None),
        (color(INTEGER, ADDED), Some(BLENDED)),
        (color(DEPTH, None), Some(ATTACH)),
        (color(BC1, None), Some(ATTACH)),
        (color(vk::Format::UNDEFINED, None), None),
    ];
    for (target, expected) in cases {
        let colors = [target];
        let targets = Targets {
            colors: &colors,
            ..Targets::default()
        };
        let state = GraphicsState::new(&stages, targets);
        let refused = refusal(&state, ALL_PARTS, true);
        assert_eq!(refused.as_deref(), expected, "{target:?}");
        assert_eq!(refusal(&state, ALL_PARTS, false), None, "in a subpass");
        assert_eq!(refusal(&state, Parts::FRAGMENT_SHADER, true), None);
    }
}

#[test]
fn dynamic_blending_leaves_blends_unchecked() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let colors = [ColorTarget {
        blend: ADDED,
        ..ColorTarget::new(INTEGER)
    }];
    let targets = Targets {
        colors: &colors,
        ..Targets::default()
    };
    let mut state = GraphicsState::new(&stages, targets);
    state.dynamic_states = &[vk::DynamicState::COLOR_BLEND_ENABLE_EXT];
    assert_eq!(refusal(&state, ALL_PARTS, true), None);
    assert_eq!(subpass_refusal(&state, ALL_PARTS, &[INTEGER]), None);
}

/// Why `state` can't blend into a subpass's `formats`, if it can't.
fn subpass_refusal(
    state: &GraphicsState<'_>,
    parts: Parts,
    formats: &[vk::Format],
) -> Option<String> {
    check_subpass_colors(state, parts, formats, |f| Ok(features(f)))
        .err()
        .map(|error| error.to_string())
}

#[test]
fn blends_go_by_the_formats_of_the_subpass() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let blended = ColorTarget {
        blend: ADDED,
        ..ColorTarget::new(RGBA8)
    };
    let colors = [ColorTarget::new(RGBA8), blended];
    let targets = Targets {
        colors: &colors,
        ..Targets::default()
    };
    let state = GraphicsState::new(&stages, targets);
    let unused = vk::Format::UNDEFINED;
    let cases = [
        ([INTEGER, RGBA8], None),
        ([INTEGER, unused], None),
        ([RGBA8, INTEGER], Some(BLENDED)),
    ];
    for (formats, expected) in cases {
        let refused = subpass_refusal(&state, ALL_PARTS, &formats);
        assert_eq!(refused.as_deref(), expected, "{formats:?}");
        let without_output = subpass_refusal(&state, Parts::FRAGMENT_SHADER, &formats);
        assert_eq!(without_output, None, "{formats:?}");
    }
}

#[test]
fn shared_exponent_targets_are_written_whole() {
    use vk::ColorComponentFlags as Channels;
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let partial = "an E5B9G9R9 target's write mask has every channel or none";
    let cases = [
        (SHARED_EXPONENT, Channels::RGBA, None),
        (SHARED_EXPONENT, Channels::empty(), None),
        (SHARED_EXPONENT, Channels::R, Some(partial)),
        (
            SHARED_EXPONENT,
            Channels::RGBA & !Channels::A,
            Some(partial),
        ),
        (RGBA8, Channels::R, None),
    ];
    for (format, write_mask, expected) in cases {
        let colors = [ColorTarget {
            write_mask,
            ..ColorTarget::new(format)
        }];
        let targets = Targets {
            colors: &colors,
            ..Targets::default()
        };
        let mut state = GraphicsState::new(&stages, targets);
        let both = |state: &GraphicsState<'_>, parts| {
            [
                refusal(state, parts, true),
                subpass_refusal(state, parts, &[format]),
            ]
        };
        for refused in both(&state, ALL_PARTS) {
            assert_eq!(refused.as_deref(), expected, "{format:?} {write_mask:?}");
        }
        assert_eq!(both(&state, Parts::FRAGMENT_SHADER), [None, None]);
        state.dynamic_states = &[vk::DynamicState::COLOR_BLEND_ENABLE_EXT];
        let with_dynamic_blends = subpass_refusal(&state, ALL_PARTS, &[format]);
        assert_eq!(with_dynamic_blends.as_deref(), expected);
        state.dynamic_states = &[vk::DynamicState::COLOR_WRITE_MASK_EXT];
        assert_eq!(both(&state, ALL_PARTS), [None, None], "set by recording");
    }
}

#[test]
fn depth_formats_are_ones_the_device_attaches() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let refused = |depth_format| {
        let targets = Targets {
            depth_format,
            ..Targets::default()
        };
        refusal(&GraphicsState::new(&stages, targets), ALL_PARTS, true)
    };
    assert_eq!(refused(DEPTH), None);
    assert_eq!(
        refused(vk::Format::D24_UNORM_S8_UINT).as_deref(),
        Some(DEPTH_STENCIL)
    );
}

#[test]
fn attributes_are_formats_vertex_buffers_hold() {
    let stages = [empty_stage(vk::ShaderStageFlags::VERTEX)];
    let attribute = |format| vk::VertexInputAttributeDescription {
        format,
        ..ATTRIBUTES[0]
    };
    let good = [attribute(RGBA8), attribute(INTEGER)];
    let bad = [attribute(RGBA8), attribute(BC1)];
    let mut state = GraphicsState::new(&stages, Targets::default());
    state.vertex_input.attributes = &good;
    assert_eq!(refusal(&state, ALL_PARTS, true), None);
    state.vertex_input.attributes = &bad;
    assert_eq!(refusal(&state, ALL_PARTS, false).as_deref(), Some(VERTICES));
    assert_eq!(
        refusal(&state, Parts::PRE_RASTERIZATION_SHADERS, true),
        None
    );
    state.dynamic_states = &[vk::DynamicState::VERTEX_INPUT_EXT];
    assert_eq!(refusal(&state, ALL_PARTS, true), None);
}

#[test]
fn vertex_input_libraries_read_attributes_beside_a_mesh_stage() {
    let stages = [empty_stage(vk::ShaderStageFlags::MESH_EXT)];
    let mut state = GraphicsState::new(&stages, Targets::default());
    state.vertex_input.attributes = &BC1_ATTRIBUTES;
    assert_eq!(refusal(&state, ALL_PARTS, true), None, "no vertex input");
    let library = refusal(&state, Parts::VERTEX_INPUT_INTERFACE, true);
    assert_eq!(library.as_deref(), Some(VERTICES));
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_formats_the_device_cant_use() {
    let Some(test) = test_device("pipelines_refuse_formats_the_device_cant_use") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let compressed = scene.pipeline(&test, |state| {
        state.vertex_input.attributes = &BC1_ATTRIBUTES;
    });
    let rendering_to = |target: &'static [ColorTarget]| {
        scene.pipeline(&test, |state| state.targets.colors = target)
    };
    let depth = rendering_to(&[ColorTarget {
        format: DEPTH,
        blend: None,
        write_mask: vk::ColorComponentFlags::RGBA,
    }]);
    let blended = rendering_to(&[ColorTarget {
        format: INTEGER,
        blend: ADDED,
        write_mask: vk::ColorComponentFlags::RGBA,
    }]);
    for (made, reason) in [(compressed, VERTICES), (depth, ATTACH), (blended, BLENDED)] {
        assert!(
            matches!(
                &made,
                Err(VulkanError::Pipeline(PipelineError::Invalid(why))) if *why == reason
            ),
            "{made:?}"
        );
    }
    drop(scene);
    test.finish();
}
