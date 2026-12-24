//! Which pipeline stages barriers, events and timestamps may name: each
//! runs on some queue families, and some need a feature.

use ash::vk;
use ash::vk::PipelineStageFlags2 as S;
use ash::vk::QueueFlags as Queues;

use super::queue_rules::{COMPUTE, GRAPHICS, OPTICAL_FLOW, SHADERS, TRANSFERS};
use super::{CommandError, CommandRecorder};
use crate::barrier::{unsupported_accesses, BarrierMasks};

/// Each stage with the queues that run it, any of which is enough, and the
/// features or extensions that allow it, any of which is enough when there
/// are some. Stages left out go on any queue.
const STAGE_RULES: &[(S, Queues, &[&str])] = &[
    (S::DRAW_INDIRECT, SHADERS, &[]),
    (S::VERTEX_INPUT, GRAPHICS, &[]),
    (S::INDEX_INPUT, GRAPHICS, &[]),
    (S::VERTEX_ATTRIBUTE_INPUT, GRAPHICS, &[]),
    (S::VERTEX_SHADER, GRAPHICS, &[]),
    (
        S::TESSELLATION_CONTROL_SHADER,
        GRAPHICS,
        &["tessellationShader"],
    ),
    (
        S::TESSELLATION_EVALUATION_SHADER,
        GRAPHICS,
        &["tessellationShader"],
    ),
    (S::GEOMETRY_SHADER, GRAPHICS, &["geometryShader"]),
    (S::TASK_SHADER_EXT, GRAPHICS, &["taskShader"]),
    (S::MESH_SHADER_EXT, GRAPHICS, &["meshShader"]),
    (S::PRE_RASTERIZATION_SHADERS, GRAPHICS, &[]),
    (S::CLUSTER_CULLING_SHADER_HUAWEI, GRAPHICS, &[]),
    (S::TRANSFORM_FEEDBACK_EXT, GRAPHICS, &["transformFeedback"]),
    (S::FRAGMENT_SHADER, GRAPHICS, &[]),
    (S::EARLY_FRAGMENT_TESTS, GRAPHICS, &[]),
    (S::LATE_FRAGMENT_TESTS, GRAPHICS, &[]),
    (S::COLOR_ATTACHMENT_OUTPUT, GRAPHICS, &[]),
    (
        S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR,
        GRAPHICS,
        &["attachmentFragmentShadingRate", "shadingRateImage"],
    ),
    (
        S::FRAGMENT_DENSITY_PROCESS_EXT,
        GRAPHICS,
        &["fragmentDensityMap"],
    ),
    (S::SUBPASS_SHADER_HUAWEI, GRAPHICS, &["subpassShading"]),
    (S::INVOCATION_MASK_HUAWEI, GRAPHICS, &["invocationMask"]),
    (S::ALL_GRAPHICS, GRAPHICS, &[]),
    (
        S::CONDITIONAL_RENDERING_EXT,
        SHADERS,
        &["conditionalRendering"],
    ),
    (S::COMMAND_PREPROCESS_NV, SHADERS, &[]),
    (S::COMPUTE_SHADER, COMPUTE, &[]),
    (
        S::RAY_TRACING_SHADER_KHR,
        COMPUTE,
        &["rayTracingPipeline", "VK_NV_ray_tracing"],
    ),
    (
        S::ACCELERATION_STRUCTURE_BUILD_KHR,
        COMPUTE,
        &["accelerationStructure"],
    ),
    (S::MICROMAP_BUILD_EXT, COMPUTE, &["micromap"]),
    (
        S::ACCELERATION_STRUCTURE_COPY_KHR,
        TRANSFERS,
        &["rayTracingMaintenance1"],
    ),
    (S::ALL_TRANSFER, TRANSFERS, &[]),
    (S::COPY, TRANSFERS, &[]),
    (S::RESOLVE, TRANSFERS, &[]),
    (S::BLIT, TRANSFERS, &[]),
    (S::CLEAR, TRANSFERS, &[]),
    (S::VIDEO_DECODE_KHR, Queues::VIDEO_DECODE_KHR, &[]),
    (S::VIDEO_ENCODE_KHR, Queues::VIDEO_ENCODE_KHR, &[]),
    (S::OPTICAL_FLOW_NV, OPTICAL_FLOW, &[]),
];

impl CommandRecorder<'_> {
    /// Checks the list's queue family runs every one of `stages`, whose
    /// features must be on.
    pub(super) fn require_pipeline_stages(&self, stages: S) -> Result<(), CommandError> {
        let device = self.device_shared();
        check_stages(stages, self.queue_flags(), |name| device.has_enabled(name))
    }

    /// Checks the list's queue family runs every stage in `masks`, and that
    /// the features its stages and accesses need are on.
    pub(super) fn require_masks(&self, masks: &BarrierMasks) -> Result<(), CommandError> {
        self.require_pipeline_stages(masks.src_stage | masks.dst_stage)?;
        check_ray_queries(masks, self.device_shared().has_enabled("rayQuery"))
    }
}

/// Checks a queue family with `queues` runs every one of `stages`, and that
/// the features they need are on, as `is_on` says of a feature or extension.
pub(super) fn check_stages(
    stages: S,
    queues: vk::QueueFlags,
    is_on: impl Fn(&str) -> bool,
) -> Result<(), CommandError> {
    let mut runners = STAGE_RULES
        .iter()
        .filter(|(stage, ..)| stages.contains(*stage))
        .map(|&(_, runners, _)| runners);
    if let Some(needed) = runners.find(|&needed| !queues.intersects(needed)) {
        return Err(CommandError::WrongQueue(needed));
    }
    match missing_stage_feature(stages, is_on) {
        Some(feature) => Err(CommandError::FeatureNotEnabled(feature)),
        None => Ok(()),
    }
}

/// Checks that only ray tracing's stages read acceleration structures in
/// `masks`, unless `ray_query` says other shaders trace rays too.
pub(super) fn check_ray_queries(masks: &BarrierMasks, ray_query: bool) -> Result<(), CommandError> {
    let sides = [
        (masks.src_stage, masks.src_access),
        (masks.dst_stage, masks.dst_access),
    ];
    let supported = sides
        .into_iter()
        .all(|(stages, accesses)| unsupported_accesses(stages, accesses, ray_query).is_empty());
    if supported {
        Ok(())
    } else {
        Err(CommandError::FeatureNotEnabled("rayQuery"))
    }
}

/// The first feature that one of `stages` needs and `is_on` says is off, if
/// any.
pub(crate) fn missing_stage_feature(
    stages: S,
    is_on: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    STAGE_RULES
        .iter()
        .filter(|(stage, ..)| stages.contains(*stage))
        .map(|&(_, _, features)| features)
        .filter(|features| !features.iter().any(|name| is_on(name)))
        .find_map(|features| features.first().copied())
}
