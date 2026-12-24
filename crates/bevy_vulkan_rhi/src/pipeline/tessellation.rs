//! Checks for tessellation state: both tessellation stages or neither,
//! patch lists exactly when tessellating, and patch sizes the device takes.

use ash::vk;

use super::graphics_check::{at_most, GraphicsLimits};
use super::{GraphicsState, PipelineError, Tessellation};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;

/// Checks the tessellation stages, state and topology of `state`, for
/// the library `parts` it describes.
pub(super) fn check_tessellation(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
    parts: Parts,
) -> Result<(), PipelineError> {
    if !parts.contains(Parts::PRE_RASTERIZATION_SHADERS) {
        return Ok(());
    }
    let has = |stage| state.stages.iter().any(|s| s.stage == stage);
    let control = has(vk::ShaderStageFlags::TESSELLATION_CONTROL);
    if control != has(vk::ShaderStageFlags::TESSELLATION_EVALUATION) {
        return Err(PipelineError::Invalid(
            "tessellation needs both a control and an evaluation stage",
        ));
    }
    // The topology is part of the vertex input, which a library may lack.
    let patches = fixed_topology(state, limits.dynamic.any_topology)
        .filter(|_| parts.contains(Parts::VERTEX_INPUT_INTERFACE))
        .map(|topology| topology == vk::PrimitiveTopology::PATCH_LIST);
    match (control, state.tessellation) {
        (false, None) if patches == Some(true) => Err(PipelineError::Invalid(
            "patch lists need tessellation stages",
        )),
        (false, None) => Ok(()),
        (false, Some(_)) => Err(PipelineError::Invalid(
            "tessellation state needs tessellation stages",
        )),
        (true, None) => Err(PipelineError::Invalid(
            "tessellation stages need tessellation state",
        )),
        (true, Some(tessellation)) => check_patches(&tessellation, patches, limits),
    }
}

/// The topology `state` assembles, of which recording can at most change
/// the list or strip; `None` when it is dynamic and `any_topology` lets it
/// be of any class.
pub(super) fn fixed_topology(
    state: &GraphicsState<'_>,
    any_topology: bool,
) -> Option<vk::PrimitiveTopology> {
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::PRIMITIVE_TOPOLOGY);
    (!(dynamic && any_topology)).then_some(state.primitive.topology)
}

/// Checks a tessellating pipeline's feature, topology and patch size.
fn check_patches(
    tessellation: &Tessellation,
    patches: Option<bool>,
    limits: &GraphicsLimits,
) -> Result<(), PipelineError> {
    if limits.features.tessellation_shader != vk::TRUE {
        return Err(PipelineError::FeatureNotEnabled("tessellationShader"));
    }
    if patches == Some(false) {
        return Err(PipelineError::Invalid("tessellation draws patch lists"));
    }
    if tessellation.patch_control_points == 0 {
        return Err(PipelineError::Invalid(
            "a patch needs at least one control point",
        ));
    }
    at_most(
        tessellation.patch_control_points,
        limits.max_tessellation_patch_size,
        "maxTessellationPatchSize",
    )
}
