//! Which create flags each kind of pipeline takes, and the features they
//! need. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk::PipelineCreateFlags2KHR as F;

use super::PipelineError;
use crate::capabilities::capability::Feature;

/// `VK_PIPELINE_CREATE_2_ENABLE_LEGACY_DITHERING_BIT_EXT`, which ash 0.38
/// doesn't name.
const ENABLE_LEGACY_DITHERING: F = F::from_raw(1 << 34);

/// A kind of pipeline, as far as its create flags go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PipelineKind {
    Compute,
    /// Complete, linked or not.
    Graphics,
    GraphicsLibrary,
    /// A library or not.
    RayTracing,
}

/// The features `flags` need, in a fixed order.
pub(super) fn flag_features(flags: F) -> Vec<Feature> {
    let needs = [
        (
            F::FAIL_ON_PIPELINE_COMPILE_REQUIRED | F::EARLY_RETURN_ON_FAILURE,
            Feature::PIPELINE_CREATION_CACHE_CONTROL,
        ),
        (
            F::CAPTURE_STATISTICS | F::CAPTURE_INTERNAL_REPRESENTATIONS,
            Feature::PIPELINE_EXECUTABLE_INFO,
        ),
        (
            F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT,
            Feature::PIPELINE_PROTECTED_ACCESS,
        ),
        (F::DESCRIPTOR_BUFFER_EXT, Feature::DESCRIPTOR_BUFFER),
        (F::INDIRECT_BINDABLE_NV, Feature::DEVICE_GENERATED_COMMANDS),
        (
            F::LINK_TIME_OPTIMIZATION_EXT | F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT,
            Feature::GRAPHICS_PIPELINE_LIBRARY,
        ),
        (
            F::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT,
            Feature::ATTACHMENT_FRAGMENT_SHADING_RATE,
        ),
        (
            F::RENDERING_FRAGMENT_DENSITY_MAP_ATTACHMENT_EXT,
            Feature::FRAGMENT_DENSITY_MAP,
        ),
        (
            F::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT | F::DEPTH_STENCIL_ATTACHMENT_FEEDBACK_LOOP_EXT,
            Feature::ATTACHMENT_FEEDBACK_LOOP_LAYOUT,
        ),
        (ENABLE_LEGACY_DITHERING, Feature::LEGACY_DITHERING),
        (
            F::RAY_TRACING_SKIP_TRIANGLES | F::RAY_TRACING_SKIP_AABBS,
            Feature::RAY_TRAVERSAL_PRIMITIVE_CULLING,
        ),
        (
            F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
            Feature::RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
        ),
        (
            F::RAY_TRACING_ALLOW_MOTION_NV,
            Feature::RAY_TRACING_MOTION_BLUR,
        ),
        (F::RAY_TRACING_OPACITY_MICROMAP_EXT, Feature::MICROMAP),
        (
            F::RAY_TRACING_DISPLACEMENT_MICROMAP_NV,
            Feature::DISPLACEMENT_MICROMAP,
        ),
    ];
    needs
        .iter()
        .filter(|(bits, _)| flags.intersects(*bits))
        .map(|&(_, feature)| feature)
        .collect()
}

/// Checks the `flags` a caller asks for on a pipeline of `kind`, where
/// `has` tells whether a feature is enabled.
pub(super) fn check_asked_flags(
    kind: PipelineKind,
    flags: F,
    has: impl Fn(Feature) -> bool,
) -> Result<(), PipelineError> {
    let compute = kind == PipelineKind::Compute;
    let rules = [
        (
            !flags.contains(F::LIBRARY),
            "make libraries with PipelineLibrary or RayTracingLibrary",
        ),
        (
            !flags.contains(F::DERIVATIVE),
            "a pipeline has no base pipeline to derive from",
        ),
        (
            !(compute && flags.contains(F::INDIRECT_BINDABLE_NV)),
            "make indirectly bindable compute pipelines with compute_indirect",
        ),
        (
            kind_flags(kind).contains(flags),
            "a create flag isn't one this kind of pipeline takes",
        ),
        (
            !flags.contains(F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT),
            "a pipeline can't have no protected access and only protected access",
        ),
        (
            !flags.contains(F::RAY_TRACING_SKIP_TRIANGLES | F::RAY_TRACING_SKIP_AABBS),
            "a pipeline can't skip both triangles and AABBs",
        ),
    ];
    if let Some(&(_, reason)) = rules.iter().find(|(holds, _)| !holds) {
        return Err(PipelineError::Invalid(reason));
    }
    match flag_features(flags)
        .into_iter()
        .find(|feature| !has(*feature))
    {
        Some(missing) => Err(PipelineError::FeatureNotEnabled(missing.name())),
        None => Ok(()),
    }
}

/// The flags Vulkan allows on a pipeline of `kind`, of those this crate
/// knows the features of.
fn kind_flags(kind: PipelineKind) -> F {
    let any = F::DISABLE_OPTIMIZATION
        | F::ALLOW_DERIVATIVES
        | F::VIEW_INDEX_FROM_DEVICE_INDEX
        | F::CAPTURE_STATISTICS
        | F::CAPTURE_INTERNAL_REPRESENTATIONS
        | F::FAIL_ON_PIPELINE_COMPILE_REQUIRED
        | F::EARLY_RETURN_ON_FAILURE
        | F::LINK_TIME_OPTIMIZATION_EXT
        | F::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT
        | F::RENDERING_FRAGMENT_DENSITY_MAP_ATTACHMENT_EXT
        | F::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT
        | F::DEPTH_STENCIL_ATTACHMENT_FEEDBACK_LOOP_EXT
        | F::DESCRIPTOR_BUFFER_EXT
        | ENABLE_LEGACY_DITHERING;
    let protection = F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT;
    let retain = F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT;
    let ray_tracing = F::RAY_TRACING_SKIP_TRIANGLES
        | F::RAY_TRACING_SKIP_AABBS
        | F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS
        | F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS
        | F::RAY_TRACING_NO_NULL_MISS_SHADERS
        | F::RAY_TRACING_NO_NULL_INTERSECTION_SHADERS
        | F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY
        | F::RAY_TRACING_ALLOW_MOTION_NV
        | F::RAY_TRACING_OPACITY_MICROMAP_EXT
        | F::RAY_TRACING_DISPLACEMENT_MICROMAP_NV;
    any | match kind {
        PipelineKind::Compute => protection | retain | F::DISPATCH_BASE,
        PipelineKind::Graphics => protection | F::INDIRECT_BINDABLE_NV,
        PipelineKind::GraphicsLibrary => protection | retain | F::INDIRECT_BINDABLE_NV,
        PipelineKind::RayTracing => retain | ray_tracing,
    }
}
