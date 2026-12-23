//! Which formats a graphics pipeline, or dynamic vertex input, can read
//! vertices from, and which a pipeline can render to. No Vulkan calls.

use ash::vk;
use ash::vk::FormatFeatureFlags2 as Features;

use super::mesh::has_mesh_stage;
use super::{ColorTarget, GraphicsState, PipelineError, Targets};
use crate::error::VulkanError;

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;

/// Checks the formats in the `parts` of `state`, whose features `features`
/// looks up, tiled any way or in buffers. A subpass has formats of its own,
/// so the targets' are checked only for `dynamic_rendering`.
pub(super) fn check_formats(
    state: &GraphicsState<'_>,
    parts: Parts,
    dynamic_rendering: bool,
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    let dynamic = |dynamic| state.dynamic_states.contains(&dynamic);
    let reads_vertices = parts.contains(Parts::VERTEX_INPUT_INTERFACE)
        && !has_mesh_stage(state.stages)
        && !dynamic(vk::DynamicState::VERTEX_INPUT_EXT);
    if reads_vertices {
        check_attribute_formats(state.vertex_input.attributes, &features)?;
    }
    if parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) && dynamic_rendering {
        let blend_set = !dynamic(vk::DynamicState::COLOR_BLEND_ENABLE_EXT);
        for color in state.targets.colors {
            check_color(color, blend_set, &features)?;
        }
        check_depth_stencil(&state.targets, &features)?;
    }
    Ok(())
}

/// Checks vertex buffers can hold the formats of `attributes`, whose
/// features `features` looks up.
pub(crate) fn check_attribute_formats(
    attributes: &[vk::VertexInputAttributeDescription],
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    for attribute in attributes {
        require(
            features(attribute.format)?.contains(Features::VERTEX_BUFFER),
            "a vertex attribute's format can't be read from vertex buffers",
        )?;
    }
    Ok(())
}

fn check_color(
    target: &ColorTarget,
    blend_set: bool,
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    if target.format == vk::Format::UNDEFINED {
        return Ok(());
    }
    let features = features(target.format)?;
    let attachable = Features::COLOR_ATTACHMENT | Features::LINEAR_COLOR_ATTACHMENT_NV;
    require(
        features.intersects(attachable),
        "a color target's format can't be a color attachment",
    )?;
    let blends = target.blend.is_some() && blend_set;
    require(
        !blends || features.contains(Features::COLOR_ATTACHMENT_BLEND),
        "a color target's format can't be blended",
    )
}

fn check_depth_stencil(
    targets: &Targets<'_>,
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    for format in [targets.depth_format, targets.stencil_format] {
        if format != vk::Format::UNDEFINED {
            require(
                features(format)?.contains(Features::DEPTH_STENCIL_ATTACHMENT),
                "the depth or stencil format can't be an attachment",
            )?;
        }
    }
    Ok(())
}

fn require(holds: bool, reason: &'static str) -> Result<(), VulkanError> {
    if holds {
        Ok(())
    } else {
        Err(PipelineError::Invalid(reason).into())
    }
}
