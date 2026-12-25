//! Rules on primitive assembly, multiview, dual-source blending and depth
//! bounds.

use ash::vk;

use super::graphics_check::{at_most, GraphicsLimits};
use super::mesh::draws_meshes;
use super::{ColorTarget, GraphicsState, PipelineError, ShaderStage};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, vulkan_1_1_properties, DeviceShared};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;
type Stage = vk::ShaderStageFlags;
type Topology = vk::PrimitiveTopology;

/// Which stages the device runs with multiview, and for how many views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MultiviewLimits {
    /// Whether `multiviewGeometryShader` is enabled.
    pub geometry: bool,
    /// Whether `multiviewTessellationShader` is enabled.
    pub tessellation: bool,
    /// Whether `multiviewMeshShader` is enabled.
    pub mesh: bool,
    /// `maxMultiviewViewCount`.
    pub max_views: u32,
    /// `maxMeshMultiviewViewCount`, or 0 without `VK_EXT_mesh_shader`.
    pub max_mesh_views: u32,
}

impl MultiviewLimits {
    /// The device's enabled features and limits.
    pub(super) fn of(device: &DeviceShared) -> Self {
        let enabled = device.enabled_features();
        let mesh = extension_properties::<vk::PhysicalDeviceMeshShaderPropertiesEXT>(
            device,
            ash::ext::mesh_shader::NAME,
        );
        Self {
            geometry: enabled.has(Feature::MULTIVIEW_GEOMETRY_SHADER),
            tessellation: enabled.has(Feature::MULTIVIEW_TESSELLATION_SHADER),
            mesh: enabled.has(Feature::MULTIVIEW_MESH_SHADER),
            max_views: vulkan_1_1_properties(device).max_multiview_view_count,
            max_mesh_views: mesh.map_or(0, |mesh| mesh.max_mesh_multiview_view_count),
        }
    }
}

/// Whether `device` lets a dynamic topology be of another class than the
/// pipeline's (`dynamicPrimitiveTopologyUnrestricted`).
pub(super) fn any_dynamic_topology(device: &DeviceShared) -> bool {
    extension_properties::<vk::PhysicalDeviceExtendedDynamicState3PropertiesEXT>(
        device,
        ash::ext::extended_dynamic_state3::NAME,
    )
    .is_some_and(|p| p.dynamic_primitive_topology_unrestricted == vk::TRUE)
}

/// Checks the states of `state` that `parts` hold against these rules.
pub(super) fn check_state_rules(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
    parts: Parts,
) -> Result<(), PipelineError> {
    if parts.contains(Parts::VERTEX_INPUT_INTERFACE) && !draws_meshes(state.stages, parts) {
        check_assembly(state, limits)?;
    }
    let view_mask = state.targets.view_mask;
    if parts.contains(Parts::PRE_RASTERIZATION_SHADERS) {
        check_multiview_stages(state.stages, view_mask, &limits.multiview_limits)?;
    }
    if parts.contains(Parts::FRAGMENT_SHADER) {
        check_depth_bounds(state, limits)?;
    }
    if parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) {
        let dual = state.targets.colors.iter().any(reads_second_source);
        let enabled = limits.features.dual_src_blend == vk::TRUE;
        first_missing(&[(dual, enabled, "dualSrcBlend")])?;
    }
    if parts.intersects(Parts::PRE_RASTERIZATION_SHADERS | Parts::FRAGMENT_SHADER) {
        let max = limits.multiview_limits.max_views;
        at_most(view_count(view_mask), max, "maxMultiviewViewCount")?;
    }
    Ok(())
}

/// The first feature that is needed but not enabled, from (needed, enabled,
/// name) entries.
fn first_missing(needs: &[(bool, bool, &'static str)]) -> Result<(), PipelineError> {
    match needs
        .iter()
        .find(|(needed, enabled, _)| *needed && !enabled)
    {
        Some((_, _, feature)) => Err(PipelineError::FeatureNotEnabled(feature)),
        None => Ok(()),
    }
}

fn check_assembly(state: &GraphicsState<'_>, limits: &GraphicsLimits) -> Result<(), PipelineError> {
    let topology = state.primitive.topology;
    let adjacency = matches!(
        topology,
        Topology::LINE_LIST_WITH_ADJACENCY
            | Topology::LINE_STRIP_WITH_ADJACENCY
            | Topology::TRIANGLE_LIST_WITH_ADJACENCY
            | Topology::TRIANGLE_STRIP_WITH_ADJACENCY
    );
    let list = matches!(
        topology,
        Topology::POINT_LIST
            | Topology::LINE_LIST
            | Topology::TRIANGLE_LIST
            | Topology::LINE_LIST_WITH_ADJACENCY
            | Topology::TRIANGLE_LIST_WITH_ADJACENCY
    );
    let restart = state.primitive.restart;
    first_missing(&[
        (
            adjacency,
            limits.features.geometry_shader == vk::TRUE,
            "geometryShader",
        ),
        (
            topology == Topology::PATCH_LIST,
            limits.features.tessellation_shader == vk::TRUE,
            "tessellationShader",
        ),
        (
            restart && list,
            limits.list_restart,
            "primitiveTopologyListRestart",
        ),
        (
            restart && topology == Topology::PATCH_LIST,
            limits.patch_list_restart,
            "primitiveTopologyPatchListRestart",
        ),
    ])
}

/// Checks the device runs `stages` for the views of `view_mask`, which is 0
/// without multiview.
pub(super) fn check_multiview_stages(
    stages: &[ShaderStage<'_>],
    view_mask: u32,
    limits: &MultiviewLimits,
) -> Result<(), PipelineError> {
    if view_mask == 0 {
        return Ok(());
    }
    let has = |stage| stages.iter().any(|s| s.stage == stage);
    let mesh = has(Stage::MESH_EXT);
    first_missing(&[
        (
            has(Stage::GEOMETRY),
            limits.geometry,
            "multiviewGeometryShader",
        ),
        (
            has(Stage::TESSELLATION_CONTROL) || has(Stage::TESSELLATION_EVALUATION),
            limits.tessellation,
            "multiviewTessellationShader",
        ),
        (mesh, limits.mesh, "multiviewMeshShader"),
    ])?;
    let mesh_views = if mesh { view_count(view_mask) } else { 0 };
    at_most(
        mesh_views,
        limits.max_mesh_views,
        "maxMeshMultiviewViewCount",
    )
}

/// Views up to the highest `view_mask` names.
fn view_count(view_mask: u32) -> u32 {
    u32::BITS - view_mask.leading_zeros()
}

fn check_depth_bounds(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
) -> Result<(), PipelineError> {
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::DEPTH_BOUNDS);
    let Some((min, max)) = state.depth_stencil.depth_bounds else {
        return Ok(());
    };
    if dynamic {
        return Ok(());
    }
    let inside = [min, max].iter().all(|bound| (0.0..=1.0).contains(bound));
    if !inside && !limits.unrestricted_depth {
        return Err(PipelineError::Invalid(
            "depth bounds are between 0 and 1 without VK_EXT_depth_range_unrestricted",
        ));
    }
    // False when either is NaN.
    let ordered = min <= max;
    if !ordered {
        return Err(PipelineError::Invalid(
            "the lower depth bound is at most the upper one",
        ));
    }
    Ok(())
}

/// Whether `target` blends with the fragment shader's second output.
fn reads_second_source(target: &ColorTarget) -> bool {
    use vk::BlendFactor as F;
    let Some(blend) = target.blend else {
        return false;
    };
    [
        blend.color.src,
        blend.color.dst,
        blend.alpha.src,
        blend.alpha.dst,
    ]
    .iter()
    .any(|factor| {
        matches!(
            *factor,
            F::SRC1_COLOR | F::ONE_MINUS_SRC1_COLOR | F::SRC1_ALPHA | F::ONE_MINUS_SRC1_ALPHA
        )
    })
}
