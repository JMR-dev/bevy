//! Unit tests for pipeline state conversions.

use ash::vk;
use bevy_vulkan_rhi::pipeline::{Blend, BlendComponent};
use wgpu_types as wgt;

use super::format::DepthFormats;
use super::state::{graphics_state, StateInput};
use super::AdapterError;

const DEPTH: DepthFormats = DepthFormats {
    d24: true,
    d24_s8: true,
    s8: true,
};

fn input<'a>(targets: &'a [Option<wgt::ColorTargetState>]) -> StateInput<'a> {
    StateInput {
        primitive: wgt::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgt::MultisampleState::default(),
        targets,
    }
}

fn color(format: wgt::TextureFormat) -> Option<wgt::ColorTargetState> {
    Some(wgt::ColorTargetState {
        format,
        blend: None,
        write_mask: wgt::ColorWrites::ALL,
    })
}

#[test]
fn primitive_state_maps_topology_winding_culling_and_restart() {
    let targets = [color(wgt::TextureFormat::Rgba8Unorm)];
    let mut state = input(&targets);
    state.primitive = wgt::PrimitiveState {
        topology: wgt::PrimitiveTopology::TriangleStrip,
        strip_index_format: Some(wgt::IndexFormat::Uint32),
        front_face: wgt::FrontFace::Cw,
        cull_mode: Some(wgt::Face::Back),
        polygon_mode: wgt::PolygonMode::Line,
        unclipped_depth: true,
        ..Default::default()
    };
    let converted = graphics_state(&state, &DEPTH).unwrap();
    assert_eq!(
        converted.primitive.topology,
        vk::PrimitiveTopology::TRIANGLE_STRIP
    );
    assert!(converted.primitive.restart);
    assert_eq!(converted.rasterization.front_face, vk::FrontFace::CLOCKWISE);
    assert_eq!(converted.rasterization.cull_mode, vk::CullModeFlags::BACK);
    assert_eq!(converted.rasterization.polygon_mode, vk::PolygonMode::LINE);
    assert!(converted.rasterization.depth_clamp);

    state.primitive.topology = wgt::PrimitiveTopology::TriangleList;
    assert!(
        !graphics_state(&state, &DEPTH).unwrap().primitive.restart,
        "lists don't restart"
    );
    state.primitive.conservative = true;
    assert!(matches!(
        graphics_state(&state, &DEPTH),
        Err(AdapterError::Unsupported(_))
    ));
}

#[test]
fn depth_stencil_state_splits_formats_and_maps_tests() {
    let targets = [];
    let mut state = input(&targets);
    let face = wgt::StencilFaceState {
        compare: wgt::CompareFunction::Equal,
        fail_op: wgt::StencilOperation::Zero,
        depth_fail_op: wgt::StencilOperation::Keep,
        pass_op: wgt::StencilOperation::IncrementWrap,
    };
    state.depth_stencil = Some(wgt::DepthStencilState {
        format: wgt::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgt::CompareFunction::GreaterEqual),
        stencil: wgt::StencilState {
            front: face,
            back: face,
            read_mask: 0xf0,
            write_mask: 0x0f,
        },
        bias: wgt::DepthBiasState {
            constant: 2,
            slope_scale: 1.5,
            clamp: 0.0,
        },
    });
    let converted = graphics_state(&state, &DEPTH).unwrap();
    assert_eq!(converted.depth_format, vk::Format::D24_UNORM_S8_UINT);
    assert_eq!(converted.stencil_format, vk::Format::D24_UNORM_S8_UINT);
    assert_eq!(
        converted.depth_stencil.depth_compare,
        Some(vk::CompareOp::GREATER_OR_EQUAL)
    );
    assert!(converted.depth_stencil.depth_write);
    let (front, _) = converted.depth_stencil.stencil.expect("stencil test");
    assert_eq!(
        (
            front.compare_op,
            front.pass_op,
            front.compare_mask,
            front.write_mask
        ),
        (
            vk::CompareOp::EQUAL,
            vk::StencilOp::INCREMENT_AND_WRAP,
            0xf0,
            0x0f
        )
    );
    let bias = converted.rasterization.depth_bias.expect("depth bias");
    assert_eq!((bias.constant, bias.slope), (2.0, 1.5));

    let depth_only = wgt::DepthStencilState {
        format: wgt::TextureFormat::Depth32Float,
        depth_write_enabled: None,
        depth_compare: None,
        stencil: wgt::StencilState::default(),
        bias: wgt::DepthBiasState::default(),
    };
    state.depth_stencil = Some(depth_only);
    let converted = graphics_state(&state, &DEPTH).unwrap();
    assert_eq!(
        (converted.depth_format, converted.stencil_format),
        (vk::Format::D32_SFLOAT, vk::Format::UNDEFINED)
    );
    assert_eq!(converted.depth_stencil.depth_compare, None);
    assert!(converted.depth_stencil.stencil.is_none());
    assert!(converted.rasterization.depth_bias.is_none());
}

#[test]
fn multisample_counts_must_be_powers_of_two() {
    let targets = [color(wgt::TextureFormat::Rgba8Unorm)];
    let mut state = input(&targets);
    state.multisample = wgt::MultisampleState {
        count: 4,
        mask: 0b1011,
        alpha_to_coverage_enabled: true,
    };
    let converted = graphics_state(&state, &DEPTH).unwrap();
    assert_eq!(converted.multisample.samples, vk::SampleCountFlags::TYPE_4);
    assert_eq!(converted.multisample.sample_mask, 0b1011);
    assert!(converted.multisample.alpha_to_coverage);
    for count in [0, 3, 128] {
        state.multisample.count = count;
        assert!(
            matches!(
                graphics_state(&state, &DEPTH),
                Err(AdapterError::Invalid(_))
            ),
            "{count}"
        );
    }
}

#[test]
fn color_targets_keep_their_slots_blends_and_masks() {
    let blend = wgt::BlendState::ALPHA_BLENDING;
    let targets = [
        Some(wgt::ColorTargetState {
            format: wgt::TextureFormat::Bgra8UnormSrgb,
            blend: Some(blend),
            write_mask: wgt::ColorWrites::COLOR,
        }),
        None,
        color(wgt::TextureFormat::Rgba16Float),
    ];
    let converted = graphics_state(&input(&targets), &DEPTH).unwrap();
    let formats: Vec<_> = converted.colors.iter().map(|c| c.format).collect();
    assert_eq!(
        formats,
        [
            vk::Format::B8G8R8A8_SRGB,
            vk::Format::UNDEFINED,
            vk::Format::R16G16B16A16_SFLOAT
        ]
    );
    assert_eq!(
        converted.colors[0].write_mask,
        vk::ColorComponentFlags::R | vk::ColorComponentFlags::G | vk::ColorComponentFlags::B
    );
    assert_eq!(
        converted.colors[1].write_mask,
        vk::ColorComponentFlags::empty()
    );
    let expected = Blend {
        color: BlendComponent {
            src: vk::BlendFactor::SRC_ALPHA,
            dst: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            op: vk::BlendOp::ADD,
        },
        alpha: BlendComponent {
            src: vk::BlendFactor::ONE,
            dst: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            op: vk::BlendOp::ADD,
        },
    };
    assert_eq!(converted.colors[0].blend, Some(expected));
    assert_eq!(
        converted.dynamic_states,
        [
            vk::DynamicState::BLEND_CONSTANTS,
            vk::DynamicState::STENCIL_REFERENCE
        ]
    );
}
