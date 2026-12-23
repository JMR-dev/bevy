//! Which create flags each kind of pipeline takes, and the features they
//! need. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk::PipelineCreateFlags2KHR as F;

use super::PipelineError;
use crate::ray_tracing::ShaderGroup;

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
pub(super) fn flag_features(flags: F) -> Vec<&'static str> {
    let needs = [
        (
            F::FAIL_ON_PIPELINE_COMPILE_REQUIRED | F::EARLY_RETURN_ON_FAILURE,
            "pipelineCreationCacheControl",
        ),
        (
            F::CAPTURE_STATISTICS | F::CAPTURE_INTERNAL_REPRESENTATIONS,
            "pipelineExecutableInfo",
        ),
        (
            F::NO_PROTECTED_ACCESS_EXT | F::PROTECTED_ACCESS_ONLY_EXT,
            "pipelineProtectedAccess",
        ),
        (F::DESCRIPTOR_BUFFER_EXT, "descriptorBuffer"),
        (F::INDIRECT_BINDABLE_NV, "deviceGeneratedCommands"),
        (
            F::LINK_TIME_OPTIMIZATION_EXT | F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT,
            "graphicsPipelineLibrary",
        ),
        (
            F::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT,
            "attachmentFragmentShadingRate",
        ),
        (
            F::RENDERING_FRAGMENT_DENSITY_MAP_ATTACHMENT_EXT,
            "fragmentDensityMap",
        ),
        (
            F::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT | F::DEPTH_STENCIL_ATTACHMENT_FEEDBACK_LOOP_EXT,
            "attachmentFeedbackLoopLayout",
        ),
        (ENABLE_LEGACY_DITHERING, "legacyDithering"),
        (
            F::RAY_TRACING_SKIP_TRIANGLES | F::RAY_TRACING_SKIP_AABBS,
            "rayTraversalPrimitiveCulling",
        ),
        (
            F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
            "rayTracingPipelineShaderGroupHandleCaptureReplay",
        ),
        (F::RAY_TRACING_ALLOW_MOTION_NV, "rayTracingMotionBlur"),
        (F::RAY_TRACING_OPACITY_MICROMAP_EXT, "micromap"),
        (
            F::RAY_TRACING_DISPLACEMENT_MICROMAP_NV,
            "displacementMicromap",
        ),
    ];
    needs
        .iter()
        .filter(|(bits, _)| flags.intersects(*bits))
        .map(|&(_, feature)| feature)
        .collect()
}

/// Checks the `flags` a caller asks for on a pipeline of `kind`, where
/// `is_on` tells whether a feature is enabled.
pub(super) fn check_asked_flags(
    kind: PipelineKind,
    flags: F,
    is_on: impl Fn(&str) -> bool,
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
    match flag_features(flags).into_iter().find(|name| !is_on(name)) {
        Some(missing) => Err(PipelineError::FeatureNotEnabled(missing)),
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

/// Checks the hit groups of `groups` have the stages that `flags` promise.
pub(super) fn check_no_null_stages(flags: F, groups: &[ShaderGroup]) -> Result<(), PipelineError> {
    for group in groups {
        let (closest_hit, any_hit) = match *group {
            ShaderGroup::General(_) => continue,
            ShaderGroup::Triangles {
                closest_hit,
                any_hit,
            }
            | ShaderGroup::Procedural {
                closest_hit,
                any_hit,
                ..
            } => (closest_hit, any_hit),
        };
        if flags.contains(F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS) && any_hit.is_none() {
            return Err(PipelineError::Invalid(
                "NO_NULL_ANY_HIT_SHADERS needs an any hit stage in every hit group",
            ));
        }
        if flags.contains(F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS) && closest_hit.is_none() {
            return Err(PipelineError::Invalid(
                "NO_NULL_CLOSEST_HIT_SHADERS needs a closest hit stage in every hit group",
            ));
        }
    }
    Ok(())
}
