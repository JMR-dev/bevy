//! Unit tests for vertex input and push constant conversion.

use ash::vk;
use bevy_mesh::VertexBufferLayout;
use wgpu_types::{VertexAttribute, VertexFormat, VertexStepMode};

use super::vertex::{immediate_range, vertex_input};
use super::AdapterError;

#[test]
fn each_buffer_becomes_a_binding_in_order() {
    let mesh = VertexBufferLayout::from_vertex_formats(
        VertexStepMode::Vertex,
        [VertexFormat::Float32x3, VertexFormat::Float32x2],
    );
    let instances = VertexBufferLayout {
        array_stride: 16,
        step_mode: VertexStepMode::Instance,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Uint32x4,
            offset: 0,
            shader_location: 5,
        }],
    };
    let converted = vertex_input(&[mesh, instances]).unwrap();

    let bindings: Vec<_> = converted
        .bindings
        .iter()
        .map(|b| (b.binding, b.stride, b.input_rate))
        .collect();
    assert_eq!(
        bindings,
        [
            (0, 20, vk::VertexInputRate::VERTEX),
            (1, 16, vk::VertexInputRate::INSTANCE)
        ]
    );
    let attributes: Vec<_> = converted
        .attributes
        .iter()
        .map(|a| (a.location, a.binding, a.format, a.offset))
        .collect();
    assert_eq!(
        attributes,
        [
            (0, 0, vk::Format::R32G32B32_SFLOAT, 0),
            (1, 0, vk::Format::R32G32_SFLOAT, 12),
            (5, 1, vk::Format::R32G32B32A32_UINT, 0)
        ]
    );
}

#[test]
fn oversized_strides_and_offsets_are_refused() {
    let wide = VertexBufferLayout {
        array_stride: u64::from(u32::MAX) + 1,
        ..VertexBufferLayout::default()
    };
    assert!(matches!(
        vertex_input(&[wide]),
        Err(AdapterError::Invalid(_))
    ));
    let far = VertexBufferLayout {
        array_stride: 4,
        step_mode: VertexStepMode::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32,
            offset: u64::from(u32::MAX) + 1,
            shader_location: 0,
        }],
    };
    assert!(matches!(
        vertex_input(&[far]),
        Err(AdapterError::Invalid(_))
    ));
}

#[test]
fn immediates_are_one_range_for_every_stage() {
    assert!(immediate_range(0).unwrap().is_none());
    let range = immediate_range(16).unwrap().unwrap();
    assert_eq!(
        (range.stage_flags, range.offset, range.size),
        (vk::ShaderStageFlags::ALL, 0, 16)
    );
    assert!(matches!(immediate_range(6), Err(AdapterError::Invalid(_))));
}
