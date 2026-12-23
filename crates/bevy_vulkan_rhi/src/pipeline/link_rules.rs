//! What the parts of a linked graphics pipeline agree on. No Vulkan calls.

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;

use super::library_parts::stage_parts;
use super::{GraphicsPipelineDesc, Multisample, PipelineError};

/// The state of a library that other libraries' parts depend on.
#[derive(Clone, Copy, Debug)]
pub(super) struct LinkState {
    /// The parts it holds.
    pub parts: Parts,
    /// The views it renders with dynamic rendering; `None` in a subpass.
    pub view_mask: Option<u32>,
    pub multisample: Multisample,
    /// What primitives are assembled from; `None` when recording picks any.
    pub topology: Option<vk::PrimitiveTopology>,
    /// The shader stages its parts hold.
    pub stages: vk::ShaderStageFlags,
}

impl LinkState {
    /// The state of a library with `parts` of `desc`. With `any_topology`,
    /// a dynamic topology can be of another class than the pipeline's.
    pub fn new(desc: &GraphicsPipelineDesc<'_>, parts: Parts, any_topology: bool) -> Self {
        let state = &desc.state;
        let recorded = state
            .dynamic_states
            .contains(&vk::DynamicState::PRIMITIVE_TOPOLOGY);
        let stages = state
            .stages
            .iter()
            .map(|stage| stage.stage)
            .filter(|&stage| parts.intersects(stage_parts(stage)))
            .fold(vk::ShaderStageFlags::empty(), |all, stage| all | stage);
        Self {
            parts,
            view_mask: desc.subpass.is_none().then_some(state.targets.view_mask),
            multisample: state.multisample,
            topology: (!(recorded && any_topology)).then_some(state.primitive.topology),
            stages,
        }
    }
}

/// Checks that `libraries`, which hold every part once, agree on the state
/// their parts share.
pub(super) fn check_link_states(libraries: &[LinkState]) -> Result<(), PipelineError> {
    let holding = |part| {
        libraries
            .iter()
            .find(|library| library.parts.contains(part))
    };
    let (Some(vertex_input), Some(pre_raster), Some(fragment), Some(output)) = (
        holding(Parts::VERTEX_INPUT_INTERFACE),
        holding(Parts::PRE_RASTERIZATION_SHADERS),
        holding(Parts::FRAGMENT_SHADER),
        holding(Parts::FRAGMENT_OUTPUT_INTERFACE),
    ) else {
        return Err(PipelineError::Invalid(
            "a linked pipeline needs all four library parts",
        ));
    };
    let same_views = match (pre_raster.view_mask, fragment.view_mask) {
        (Some(vertices), Some(fragments)) => vertices == fragments,
        _ => true,
    };
    let rules = [
        (
            same_views,
            "linked shader libraries render the same view mask",
        ),
        (
            same_multisample(&fragment.multisample, &output.multisample),
            "linked fragment libraries have the same multisample state",
        ),
        (
            patches_match(vertex_input.topology, pre_raster.stages),
            "linked patch lists and tessellation stages go together",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some(&(_, reason)) => Err(PipelineError::Invalid(reason)),
        None => Ok(()),
    }
}

/// Whether two multisample states pass the same values to Vulkan, which
/// compares them even where recording replaces them.
fn same_multisample(a: &Multisample, b: &Multisample) -> bool {
    a.samples == b.samples
        && a.min_sample_shading == b.min_sample_shading
        && passed_mask(a) == passed_mask(b)
        && a.alpha_to_coverage == b.alpha_to_coverage
        && a.alpha_to_one == b.alpha_to_one
}

/// The sample mask's words Vulkan reads: the second only past 32 samples.
fn passed_mask(state: &Multisample) -> u64 {
    if state.samples.as_raw() > 32 {
        state.sample_mask
    } else {
        state.sample_mask & u64::from(u32::MAX)
    }
}

/// Whether `topology` is a patch list exactly when `stages` tessellate.
/// Mesh shaders read no vertex input, and recording may pick the topology.
fn patches_match(topology: Option<vk::PrimitiveTopology>, stages: vk::ShaderStageFlags) -> bool {
    let tessellates = stages.contains(vk::ShaderStageFlags::TESSELLATION_CONTROL);
    let mesh = stages.contains(vk::ShaderStageFlags::MESH_EXT);
    match topology {
        Some(topology) if !mesh => (topology == vk::PrimitiveTopology::PATCH_LIST) == tessellates,
        _ => true,
    }
}
