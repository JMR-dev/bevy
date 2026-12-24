//! Which formats a graphics pipeline, or dynamic vertex input, can read
//! vertices from, and which a pipeline can render to. No Vulkan calls.

use ash::vk;
use ash::vk::FormatFeatureFlags2 as Features;

use super::mesh::draws_meshes;
use super::{ColorTarget, GraphicsState, PipelineError, Targets};
use crate::error::VulkanError;

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;

/// Checks the formats in the `parts` of `state`, whose features `features`
/// looks up, tiled any way or in buffers. A subpass has formats of its own,
/// so the targets' are checked only for `dynamic_rendering`; see
/// [`check_subpass_colors`].
pub(super) fn check_formats(
    state: &GraphicsState<'_>,
    parts: Parts,
    dynamic_rendering: bool,
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    let dynamic = |dynamic| state.dynamic_states.contains(&dynamic);
    let reads_vertices = parts.contains(Parts::VERTEX_INPUT_INTERFACE)
        && !draws_meshes(state.stages, parts)
        && !dynamic(vk::DynamicState::VERTEX_INPUT_EXT);
    if reads_vertices {
        check_attribute_formats(state.vertex_input.attributes, &features)?;
    }
    if parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) && dynamic_rendering {
        for color in state.targets.colors {
            check_color(color, sets_blending(state), &features)?;
            check_write_mask(state, color, color.format)?;
        }
        check_depth_stencil(&state.targets, &features)?;
    }
    Ok(())
}

/// Checks the `parts` of `state` blend only into those of a subpass's color
/// `formats` that can, and write whole texels where the format needs it. An
/// unused attachment's is `UNDEFINED`.
pub(super) fn check_subpass_colors(
    state: &GraphicsState<'_>,
    parts: Parts,
    formats: &[vk::Format],
    features: impl Fn(vk::Format) -> Result<Features, VulkanError>,
) -> Result<(), VulkanError> {
    if !parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) {
        return Ok(());
    }
    for (target, &format) in state.targets.colors.iter().zip(formats) {
        if target.blend.is_some() && sets_blending(state) && format != vk::Format::UNDEFINED {
            check_blend(features(format)?)?;
        }
        check_write_mask(state, target, format)?;
    }
    Ok(())
}

/// Checks `state` writes every channel of `target` or none if `format`
/// shares an exponent between them, unless recording sets the mask.
fn check_write_mask(
    state: &GraphicsState<'_>,
    target: &ColorTarget,
    format: vk::Format,
) -> Result<(), VulkanError> {
    let all = vk::ColorComponentFlags::RGBA;
    let some = target.write_mask.intersects(all) && !target.write_mask.contains(all);
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::COLOR_WRITE_MASK_EXT);
    require(
        format != vk::Format::E5B9G9R9_UFLOAT_PACK32 || !some || dynamic,
        "an E5B9G9R9 target's write mask has every channel or none",
    )
}

/// Whether `state` says which colors blend, rather than leaving it to
/// recording.
fn sets_blending(state: &GraphicsState<'_>) -> bool {
    !state
        .dynamic_states
        .contains(&vk::DynamicState::COLOR_BLEND_ENABLE_EXT)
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
    if target.blend.is_some() && blend_set {
        check_blend(features)?;
    }
    Ok(())
}

/// Checks a format with `features` can be blended into.
fn check_blend(features: Features) -> Result<(), VulkanError> {
    require(
        features.contains(Features::COLOR_ATTACHMENT_BLEND),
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
