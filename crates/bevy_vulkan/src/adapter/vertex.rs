//! Vertex buffer layouts and immediates (push constants), as wgpu-hal's
//! Vulkan backend converts them.

use alloc::vec::Vec;

use ash::vk;
use bevy_mesh::VertexBufferLayout;
use wgpu_types as wgt;

use super::format::vertex_format;
use super::AdapterError;

/// Vertex input bindings and attributes, owned so a pipeline description
/// can borrow them.
#[derive(Clone, Debug, Default)]
pub struct ConvertedVertexInput {
    /// One binding per buffer, numbered by its index in the layout list.
    pub bindings: Vec<vk::VertexInputBindingDescription>,
    /// Every buffer's attributes, bound to that buffer's binding.
    pub attributes: Vec<vk::VertexInputAttributeDescription>,
}

/// Converts `buffers`: buffer `i` becomes binding `i`.
pub fn vertex_input(buffers: &[VertexBufferLayout]) -> Result<ConvertedVertexInput, AdapterError> {
    let mut converted = ConvertedVertexInput::default();
    for (binding, buffer) in (0_u32..).zip(buffers) {
        converted.bindings.push(vk::VertexInputBindingDescription {
            binding,
            stride: narrow(
                buffer.array_stride,
                "vertex buffer strides must fit in 32 bits",
            )?,
            input_rate: input_rate(buffer.step_mode),
        });
        for attribute in &buffer.attributes {
            converted
                .attributes
                .push(vk::VertexInputAttributeDescription {
                    location: attribute.shader_location,
                    binding,
                    format: vertex_format(attribute.format),
                    offset: narrow(
                        attribute.offset,
                        "vertex attribute offsets must fit in 32 bits",
                    )?,
                });
        }
    }
    Ok(converted)
}

/// One push constant range of `size` bytes, visible to every stage as
/// wgpu-hal declares it, or `None` for a pipeline without immediates.
pub fn immediate_range(size: u32) -> Result<Option<vk::PushConstantRange>, AdapterError> {
    if size == 0 {
        return Ok(None);
    }
    if !size.is_multiple_of(4) {
        return Err(AdapterError::Invalid(
            "immediate sizes must be multiples of 4",
        ));
    }
    Ok(Some(vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::ALL,
        offset: 0,
        size,
    }))
}

fn input_rate(step: wgt::VertexStepMode) -> vk::VertexInputRate {
    match step {
        wgt::VertexStepMode::Vertex => vk::VertexInputRate::VERTEX,
        wgt::VertexStepMode::Instance => vk::VertexInputRate::INSTANCE,
    }
}

fn narrow(value: u64, error: &'static str) -> Result<u32, AdapterError> {
    u32::try_from(value).map_err(|_| AdapterError::Invalid(error))
}
