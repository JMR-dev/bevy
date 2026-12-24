//! What the parts of a linked graphics pipeline agree on. No Vulkan calls.

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::library_parts::stage_parts;
use super::tessellation::fixed_topology;
use super::{GraphicsPipelineDesc, Multisample, PipelineError};
use crate::shading_rate::FragmentShadingRate;

/// What a library's parts draw into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkTarget {
    /// Dynamic rendering of the views in this mask.
    Rendering(u32),
    /// The subpass at this index of a render pass.
    Subpass(u32),
}

/// The state of a library that other libraries' parts depend on.
#[derive(Clone, Copy, Debug)]
pub(super) struct LinkState {
    /// The parts it holds.
    pub parts: Parts,
    pub target: LinkTarget,
    /// The fragment size and combiners it was made with, or Vulkan's default.
    pub shading_rate: FragmentShadingRate,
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
        let stages = state
            .stages
            .iter()
            .map(|stage| stage.stage)
            .filter(|&stage| parts.intersects(stage_parts(stage)))
            .fold(vk::ShaderStageFlags::empty(), |all, stage| all | stage);
        Self {
            parts,
            target: match desc.subpass {
                Some(subpass) => LinkTarget::Subpass(subpass.index),
                None => LinkTarget::Rendering(state.targets.view_mask),
            },
            shading_rate: state.shading_rate.unwrap_or(FragmentShadingRate::new(1, 1)),
            multisample: state.multisample,
            topology: fixed_topology(state, any_topology),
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
    let subpass = subpass_of(fragment);
    let rules = [
        (
            subpass_of(pre_raster) == subpass && subpass_of(output) == subpass,
            "linked libraries draw in the same subpass, or all outside one",
        ),
        (
            pre_raster.target == fragment.target,
            "linked shader libraries render the same view mask",
        ),
        (
            pre_raster.shading_rate == fragment.shading_rate,
            "linked shader libraries have the same shading rate",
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

/// Checks a pipeline linked with `flags` fits the flags its `libraries`
/// were made with. All the flags include any the RHI adds.
pub(super) fn check_link_flags(flags: F, libraries: &[F]) -> Result<(), PipelineError> {
    let all_have = |flag| libraries.iter().all(|library| library.contains(flag));
    let capture = F::CAPTURE_INTERNAL_REPRESENTATIONS;
    let none_captures = !libraries.iter().any(|library| library.contains(capture));
    let buffers = F::DESCRIPTOR_BUFFER_EXT;
    let protection = F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT;
    let same_protection = libraries
        .iter()
        .all(|&library| library & protection == flags & protection);
    let rules = [
        (
            !flags.contains(F::LINK_TIME_OPTIMIZATION_EXT)
                || all_have(F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT),
            "link-time optimization needs libraries that retained its info",
        ),
        (
            none_captures || all_have(capture),
            "linked libraries all capture internal representations, or none does",
        ),
        (
            same_protection,
            "a linked pipeline has its libraries' protected access flags",
        ),
        (
            libraries
                .iter()
                .all(|library| library.contains(buffers) == flags.contains(buffers)),
            "a pipeline and its libraries all use descriptor buffers or none do",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some(&(_, reason)) => Err(PipelineError::Invalid(reason)),
        None => Ok(()),
    }
}

/// The index of the subpass `library` draws in; `None` with dynamic
/// rendering.
fn subpass_of(library: &LinkState) -> Option<u32> {
    match library.target {
        LinkTarget::Subpass(index) => Some(index),
        LinkTarget::Rendering(_) => None,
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
