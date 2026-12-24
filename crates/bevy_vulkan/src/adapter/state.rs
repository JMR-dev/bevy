//! Graphics pipeline state from `wgpu-types` to the RHI's description.
//! Enum maps follow wgpu-hal 31's `vulkan/conv.rs` (MIT or Apache-2.0).

use alloc::vec::Vec;

use ash::vk;
use bevy_vulkan_rhi::image::format::aspects;
use bevy_vulkan_rhi::pipeline::{
    Blend, BlendComponent, ColorTarget, DepthBias, DepthStencil, Multisample, Primitive,
    Rasterization,
};
use wgpu_types as wgt;

use super::format::{texture_format, DepthFormats};
use super::AdapterError;

/// The parts of a wgpu render pipeline descriptor that set fixed state.
#[derive(Clone, Debug)]
pub struct StateInput<'a> {
    /// Primitive assembly and rasterization.
    pub primitive: wgt::PrimitiveState,
    /// Depth and stencil, if the pipeline has a depth-stencil attachment.
    pub depth_stencil: Option<wgt::DepthStencilState>,
    /// Multisampling.
    pub multisample: wgt::MultisampleState,
    /// Color targets by location; `None` leaves a location unused.
    pub targets: &'a [Option<wgt::ColorTargetState>],
}

/// The RHI state for a [`StateInput`].
#[derive(Clone, Debug)]
pub struct ConvertedState {
    /// Primitive assembly.
    pub primitive: Primitive,
    /// Rasterization, including depth bias.
    pub rasterization: Rasterization,
    /// Multisampling.
    pub multisample: Multisample,
    /// Depth and stencil tests.
    pub depth_stencil: DepthStencil,
    /// Color targets by location.
    pub colors: Vec<ColorTarget>,
    /// The depth attachment's format, or `UNDEFINED`.
    pub depth_format: vk::Format,
    /// The stencil attachment's format, or `UNDEFINED`.
    pub stencil_format: vk::Format,
    /// States wgpu sets while recording: blend constants and stencil reference.
    pub dynamic_states: [vk::DynamicState; 2],
}

/// Converts `input`, refusing what the RHI can't express yet.
pub fn graphics_state(
    input: &StateInput<'_>,
    depth: &DepthFormats,
) -> Result<ConvertedState, AdapterError> {
    if input.primitive.conservative {
        return Err(AdapterError::Unsupported("conservative rasterization"));
    }
    let mut rasterization = rasterization(&input.primitive);
    let (depth_stencil, depth_format, stencil_format) = match &input.depth_stencil {
        Some(state) => {
            rasterization.depth_bias = depth_bias(&state.bias);
            depth_stencil_state(state, depth)
        }
        None => (
            DepthStencil::default(),
            vk::Format::UNDEFINED,
            vk::Format::UNDEFINED,
        ),
    };
    Ok(ConvertedState {
        primitive: primitive(&input.primitive),
        rasterization,
        multisample: multisample(&input.multisample)?,
        depth_stencil,
        colors: input
            .targets
            .iter()
            .map(|target| color_target(target.as_ref(), depth))
            .collect(),
        depth_format,
        stencil_format,
        dynamic_states: [
            vk::DynamicState::BLEND_CONSTANTS,
            vk::DynamicState::STENCIL_REFERENCE,
        ],
    })
}

fn primitive(state: &wgt::PrimitiveState) -> Primitive {
    let topology = match state.topology {
        wgt::PrimitiveTopology::PointList => vk::PrimitiveTopology::POINT_LIST,
        wgt::PrimitiveTopology::LineList => vk::PrimitiveTopology::LINE_LIST,
        wgt::PrimitiveTopology::LineStrip => vk::PrimitiveTopology::LINE_STRIP,
        wgt::PrimitiveTopology::TriangleList => vk::PrimitiveTopology::TRIANGLE_LIST,
        wgt::PrimitiveTopology::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
    };
    // wgpu restarts strips whenever they have an index format.
    let restart = state.topology.is_strip() && state.strip_index_format.is_some();
    Primitive { topology, restart }
}

fn rasterization(state: &wgt::PrimitiveState) -> Rasterization {
    Rasterization {
        polygon_mode: match state.polygon_mode {
            wgt::PolygonMode::Fill => vk::PolygonMode::FILL,
            wgt::PolygonMode::Line => vk::PolygonMode::LINE,
            wgt::PolygonMode::Point => vk::PolygonMode::POINT,
        },
        cull_mode: match state.cull_mode {
            None => vk::CullModeFlags::NONE,
            Some(wgt::Face::Front) => vk::CullModeFlags::FRONT,
            Some(wgt::Face::Back) => vk::CullModeFlags::BACK,
        },
        front_face: match state.front_face {
            wgt::FrontFace::Cw => vk::FrontFace::CLOCKWISE,
            wgt::FrontFace::Ccw => vk::FrontFace::COUNTER_CLOCKWISE,
        },
        depth_clamp: state.unclipped_depth,
        depth_bias: None,
        line_width: 1.0,
    }
}

fn depth_bias(bias: &wgt::DepthBiasState) -> Option<DepthBias> {
    bias.is_enabled().then_some(DepthBias {
        constant: bias.constant as f32,
        clamp: bias.clamp,
        slope: bias.slope_scale,
    })
}

/// The depth and stencil tests, and the depth and stencil formats.
fn depth_stencil_state(
    state: &wgt::DepthStencilState,
    depth: &DepthFormats,
) -> (DepthStencil, vk::Format, vk::Format) {
    let format = texture_format(state.format, depth);
    let has = |aspect| {
        if aspects(format).contains(aspect) {
            format
        } else {
            vk::Format::UNDEFINED
        }
    };
    let stencil = &state.stencil;
    let face =
        |face: &wgt::StencilFaceState| stencil_face(face, stencil.read_mask, stencil.write_mask);
    let tests = DepthStencil {
        depth_compare: state.depth_compare.map(compare_op),
        depth_write: state.depth_write_enabled.unwrap_or(false),
        stencil: stencil
            .is_enabled()
            .then(|| (face(&stencil.front), face(&stencil.back))),
        depth_bounds: None,
    };
    (
        tests,
        has(vk::ImageAspectFlags::DEPTH),
        has(vk::ImageAspectFlags::STENCIL),
    )
}

fn stencil_face(
    face: &wgt::StencilFaceState,
    compare_mask: u32,
    write_mask: u32,
) -> vk::StencilOpState {
    vk::StencilOpState {
        fail_op: stencil_op(face.fail_op),
        pass_op: stencil_op(face.pass_op),
        depth_fail_op: stencil_op(face.depth_fail_op),
        compare_op: compare_op(face.compare),
        compare_mask,
        write_mask,
        // Set while recording, as wgpu does.
        reference: 0,
    }
}

fn stencil_op(op: wgt::StencilOperation) -> vk::StencilOp {
    match op {
        wgt::StencilOperation::Keep => vk::StencilOp::KEEP,
        wgt::StencilOperation::Zero => vk::StencilOp::ZERO,
        wgt::StencilOperation::Replace => vk::StencilOp::REPLACE,
        wgt::StencilOperation::Invert => vk::StencilOp::INVERT,
        wgt::StencilOperation::IncrementClamp => vk::StencilOp::INCREMENT_AND_CLAMP,
        wgt::StencilOperation::IncrementWrap => vk::StencilOp::INCREMENT_AND_WRAP,
        wgt::StencilOperation::DecrementClamp => vk::StencilOp::DECREMENT_AND_CLAMP,
        wgt::StencilOperation::DecrementWrap => vk::StencilOp::DECREMENT_AND_WRAP,
    }
}

/// A depth, stencil or sampler comparison.
pub fn compare_op(function: wgt::CompareFunction) -> vk::CompareOp {
    match function {
        wgt::CompareFunction::Never => vk::CompareOp::NEVER,
        wgt::CompareFunction::Less => vk::CompareOp::LESS,
        wgt::CompareFunction::LessEqual => vk::CompareOp::LESS_OR_EQUAL,
        wgt::CompareFunction::Equal => vk::CompareOp::EQUAL,
        wgt::CompareFunction::GreaterEqual => vk::CompareOp::GREATER_OR_EQUAL,
        wgt::CompareFunction::Greater => vk::CompareOp::GREATER,
        wgt::CompareFunction::NotEqual => vk::CompareOp::NOT_EQUAL,
        wgt::CompareFunction::Always => vk::CompareOp::ALWAYS,
    }
}

fn multisample(state: &wgt::MultisampleState) -> Result<Multisample, AdapterError> {
    if !state.count.is_power_of_two() || state.count > 64 {
        return Err(AdapterError::Invalid(
            "sample counts are powers of two up to 64",
        ));
    }
    Ok(Multisample {
        samples: vk::SampleCountFlags::from_raw(state.count),
        sample_mask: state.mask,
        alpha_to_coverage: state.alpha_to_coverage_enabled,
        ..Multisample::default()
    })
}

/// A target, or an unused location that writes nothing.
fn color_target(target: Option<&wgt::ColorTargetState>, depth: &DepthFormats) -> ColorTarget {
    let Some(target) = target else {
        return ColorTarget {
            write_mask: vk::ColorComponentFlags::empty(),
            ..ColorTarget::new(vk::Format::UNDEFINED)
        };
    };
    let writes = [
        (wgt::ColorWrites::RED, vk::ColorComponentFlags::R),
        (wgt::ColorWrites::GREEN, vk::ColorComponentFlags::G),
        (wgt::ColorWrites::BLUE, vk::ColorComponentFlags::B),
        (wgt::ColorWrites::ALPHA, vk::ColorComponentFlags::A),
    ];
    let write_mask = writes
        .iter()
        .filter(|(wgpu, _)| target.write_mask.contains(*wgpu))
        .fold(vk::ColorComponentFlags::empty(), |mask, (_, vulkan)| {
            mask | *vulkan
        });
    ColorTarget {
        format: texture_format(target.format, depth),
        blend: target.blend.map(|blend| Blend {
            color: blend_component(&blend.color),
            alpha: blend_component(&blend.alpha),
        }),
        write_mask,
    }
}

fn blend_component(component: &wgt::BlendComponent) -> BlendComponent {
    BlendComponent {
        src: blend_factor(component.src_factor),
        dst: blend_factor(component.dst_factor),
        op: match component.operation {
            wgt::BlendOperation::Add => vk::BlendOp::ADD,
            wgt::BlendOperation::Subtract => vk::BlendOp::SUBTRACT,
            wgt::BlendOperation::ReverseSubtract => vk::BlendOp::REVERSE_SUBTRACT,
            wgt::BlendOperation::Min => vk::BlendOp::MIN,
            wgt::BlendOperation::Max => vk::BlendOp::MAX,
        },
    }
}

fn blend_factor(factor: wgt::BlendFactor) -> vk::BlendFactor {
    use wgt::BlendFactor as Bf;
    match factor {
        Bf::Zero => vk::BlendFactor::ZERO,
        Bf::One => vk::BlendFactor::ONE,
        Bf::Src => vk::BlendFactor::SRC_COLOR,
        Bf::OneMinusSrc => vk::BlendFactor::ONE_MINUS_SRC_COLOR,
        Bf::SrcAlpha => vk::BlendFactor::SRC_ALPHA,
        Bf::OneMinusSrcAlpha => vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        Bf::Dst => vk::BlendFactor::DST_COLOR,
        Bf::OneMinusDst => vk::BlendFactor::ONE_MINUS_DST_COLOR,
        Bf::DstAlpha => vk::BlendFactor::DST_ALPHA,
        Bf::OneMinusDstAlpha => vk::BlendFactor::ONE_MINUS_DST_ALPHA,
        Bf::SrcAlphaSaturated => vk::BlendFactor::SRC_ALPHA_SATURATE,
        Bf::Constant => vk::BlendFactor::CONSTANT_COLOR,
        Bf::OneMinusConstant => vk::BlendFactor::ONE_MINUS_CONSTANT_COLOR,
        Bf::Src1 => vk::BlendFactor::SRC1_COLOR,
        Bf::OneMinusSrc1 => vk::BlendFactor::ONE_MINUS_SRC1_COLOR,
        Bf::Src1Alpha => vk::BlendFactor::SRC1_ALPHA,
        Bf::OneMinusSrc1Alpha => vk::BlendFactor::ONE_MINUS_SRC1_ALPHA,
    }
}
