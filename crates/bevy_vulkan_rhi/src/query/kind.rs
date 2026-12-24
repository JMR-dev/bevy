//! Query kinds, their requirements and results, without Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::QueryError;
use crate::video::VideoProfile;

/// What a query pool's queries measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryKind {
    /// Samples that passed the depth and stencil tests.
    Occlusion,
    /// The counters `flags` names, in bit order.
    PipelineStatistics(vk::QueryPipelineStatisticFlags),
    /// Device clock ticks when a stage finished.
    Timestamp,
    /// Primitives written to and needed by a transform feedback stream.
    TransformFeedbackStream,
    /// An acceleration structure's size after compaction.
    AccelerationStructureCompactedSize,
    /// An acceleration structure's serialized size.
    AccelerationStructureSerializationSize,
    /// Bottom-level pointers in a serialized top-level structure. Needs
    /// `rayTracingMaintenance1`.
    AccelerationStructureSerializationBottomLevelPointers,
    /// An acceleration structure's size. Needs `rayTracingMaintenance1`.
    AccelerationStructureSize,
    /// A micromap's size after compaction.
    MicromapCompactedSize,
    /// A micromap's serialized size.
    MicromapSerializationSize,
    /// Primitives mesh shaders emitted.
    MeshPrimitivesGenerated,
    /// What a video encode wrote, as `flags` names, in bit order, then
    /// the encode's status as the last word: a
    /// `vk::QueryResultStatusKHR`, sign-extended to 64 bits. Read as an
    /// `i64`, a negative status means the encode failed, so check it
    /// before using the other values.
    VideoEncodeFeedback {
        /// The encode profile the queries are for.
        profile: VideoProfile,
        /// The values each query reports.
        flags: vk::VideoEncodeFeedbackFlagsKHR,
    },
    /// Only whether a video coding operation succeeded: its status, as
    /// for [`Self::VideoEncodeFeedback`], is the only word.
    ResultStatusOnly {
        /// The profile the queries are for.
        profile: VideoProfile,
    },
}

/// The enabled features query kinds depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryFeatures {
    /// `pipelineStatisticsQuery`.
    pub pipeline_statistics: bool,
    /// `occlusionQueryPrecise`.
    pub precise_occlusion: bool,
    /// `hostQueryReset`.
    pub host_reset: bool,
    /// `transformFeedback`, with `VK_EXT_transform_feedback`.
    pub transform_feedback: bool,
    /// `accelerationStructure`, with `VK_KHR_acceleration_structure`.
    pub acceleration_structure: bool,
    /// `rayTracingMaintenance1`, with `VK_KHR_ray_tracing_maintenance1`.
    pub ray_tracing_maintenance1: bool,
    /// `micromap`, with `VK_EXT_opacity_micromap`.
    pub micromap: bool,
    /// `meshShaderQueries`, with `VK_EXT_mesh_shader`.
    pub mesh_queries: bool,
    /// `VK_KHR_video_encode_queue` is enabled.
    pub video_encode: bool,
    /// `VK_KHR_video_queue` is enabled.
    pub video_queue: bool,
}

/// The pipeline statistics core Vulkan defines.
const CORE_STATISTICS: vk::QueryPipelineStatisticFlags =
    vk::QueryPipelineStatisticFlags::from_raw(0x7ff);

/// The task and mesh shader invocation counters, which need
/// `meshShaderQueries`.
const MESH_STATISTICS: vk::QueryPipelineStatisticFlags = vk::QueryPipelineStatisticFlags::from_raw(
    vk::QueryPipelineStatisticFlags::TASK_SHADER_INVOCATIONS_EXT.as_raw()
        | vk::QueryPipelineStatisticFlags::MESH_SHADER_INVOCATIONS_EXT.as_raw(),
);

impl QueryKind {
    /// The Vulkan query type.
    pub fn raw(self) -> vk::QueryType {
        use vk::QueryType as T;
        match self {
            Self::Occlusion => T::OCCLUSION,
            Self::PipelineStatistics(_) => T::PIPELINE_STATISTICS,
            Self::Timestamp => T::TIMESTAMP,
            Self::TransformFeedbackStream => T::TRANSFORM_FEEDBACK_STREAM_EXT,
            Self::AccelerationStructureCompactedSize => {
                T::ACCELERATION_STRUCTURE_COMPACTED_SIZE_KHR
            }
            Self::AccelerationStructureSerializationSize => {
                T::ACCELERATION_STRUCTURE_SERIALIZATION_SIZE_KHR
            }
            Self::AccelerationStructureSerializationBottomLevelPointers => {
                T::ACCELERATION_STRUCTURE_SERIALIZATION_BOTTOM_LEVEL_POINTERS_KHR
            }
            Self::AccelerationStructureSize => T::ACCELERATION_STRUCTURE_SIZE_KHR,
            Self::MicromapCompactedSize => T::MICROMAP_COMPACTED_SIZE_EXT,
            Self::MicromapSerializationSize => T::MICROMAP_SERIALIZATION_SIZE_EXT,
            Self::MeshPrimitivesGenerated => T::MESH_PRIMITIVES_GENERATED_EXT,
            Self::VideoEncodeFeedback { .. } => T::VIDEO_ENCODE_FEEDBACK_KHR,
            Self::ResultStatusOnly { .. } => T::RESULT_STATUS_ONLY_KHR,
        }
    }

    /// How many values one query produces.
    pub fn values(self) -> usize {
        match self {
            Self::PipelineStatistics(flags) => flags.as_raw().count_ones() as usize,
            Self::VideoEncodeFeedback { flags, .. } => flags.as_raw().count_ones() as usize,
            Self::TransformFeedbackStream => 2,
            Self::ResultStatusOnly { .. } => 0,
            _ => 1,
        }
    }

    /// Whether results end in a status, read with `WITH_STATUS`, in
    /// place of an availability value.
    pub fn reports_status(self) -> bool {
        self.video_profile().is_some()
    }

    /// The profile a video query is for; `None` for other kinds.
    pub fn video_profile(self) -> Option<VideoProfile> {
        match self {
            Self::VideoEncodeFeedback { profile, .. } | Self::ResultStatusOnly { profile } => {
                Some(profile)
            }
            _ => None,
        }
    }

    /// The pipeline statistics flags, empty for other kinds.
    pub fn statistics(self) -> vk::QueryPipelineStatisticFlags {
        match self {
            Self::PipelineStatistics(flags) => flags,
            _ => vk::QueryPipelineStatisticFlags::empty(),
        }
    }
}

/// Checks the device can make pools of `kind`. [`super::QueryPool::new`]
/// also checks what isn't a feature: the `transformFeedbackQueries`
/// property, and what the device does with video profiles.
pub fn check_kind(kind: QueryKind, features: &QueryFeatures) -> Result<(), QueryError> {
    match kind {
        QueryKind::Occlusion | QueryKind::Timestamp => Ok(()),
        QueryKind::PipelineStatistics(flags) => check_statistics(flags, features),
        QueryKind::TransformFeedbackStream => {
            require(features.transform_feedback, "transformFeedback")
        }
        QueryKind::MicromapCompactedSize | QueryKind::MicromapSerializationSize => {
            require(features.micromap, "micromap")
        }
        QueryKind::MeshPrimitivesGenerated => require(features.mesh_queries, "meshShaderQueries"),
        QueryKind::VideoEncodeFeedback { profile, flags } => {
            check_feedback(&profile, flags, features)
        }
        QueryKind::ResultStatusOnly { .. } => require(features.video_queue, "VK_KHR_video_queue"),
        QueryKind::AccelerationStructureCompactedSize
        | QueryKind::AccelerationStructureSerializationSize => {
            require(features.acceleration_structure, "accelerationStructure")
        }
        QueryKind::AccelerationStructureSize
        | QueryKind::AccelerationStructureSerializationBottomLevelPointers => {
            require(features.acceleration_structure, "accelerationStructure")?;
            require(features.ray_tracing_maintenance1, "rayTracingMaintenance1")
        }
    }
}

/// Checks the device has transform feedback stream queries, as `supported`
/// says, if `kind` is one.
pub(super) fn check_stream_support(kind: QueryKind, supported: bool) -> Result<(), QueryError> {
    if supported || kind != QueryKind::TransformFeedbackStream {
        Ok(())
    } else {
        Err(QueryError::Invalid(
            "the device has no transform feedback stream queries",
        ))
    }
}

/// Checks one of the device's queue families supports result status
/// queries. `families` says for each whether it does.
pub(crate) fn check_status_families(
    families: impl IntoIterator<Item = bool>,
) -> Result<(), QueryError> {
    if families.into_iter().any(|supported| supported) {
        Ok(())
    } else {
        Err(QueryError::Invalid(
            "no queue family supports result status queries",
        ))
    }
}

fn require(enabled: bool, feature: &'static str) -> Result<(), QueryError> {
    if enabled {
        Ok(())
    } else {
        Err(QueryError::FeatureNotEnabled(feature))
    }
}

fn check_feedback(
    profile: &VideoProfile,
    flags: vk::VideoEncodeFeedbackFlagsKHR,
    features: &QueryFeatures,
) -> Result<(), QueryError> {
    require(features.video_encode, "VK_KHR_video_encode_queue")?;
    if flags.is_empty() {
        return Err(QueryError::Invalid(
            "encode feedback reports at least one value",
        ));
    }
    if profile.codec.is_decode() {
        return Err(QueryError::Invalid(
            "encode feedback queries take an encode profile",
        ));
    }
    Ok(())
}

fn check_statistics(
    flags: vk::QueryPipelineStatisticFlags,
    features: &QueryFeatures,
) -> Result<(), QueryError> {
    if !features.pipeline_statistics {
        return Err(QueryError::FeatureNotEnabled("pipelineStatisticsQuery"));
    }
    let allowed = if features.mesh_queries {
        CORE_STATISTICS | MESH_STATISTICS
    } else {
        CORE_STATISTICS
    };
    if flags.is_empty() || !allowed.contains(flags) {
        return Err(QueryError::Invalid(
            "pipeline statistics name one or more counters the device has on",
        ));
    }
    Ok(())
}

/// Checks `count` queries from `first` lie within a pool of `size`.
pub fn check_range(first: u32, count: u32, size: u32) -> Result<(), QueryError> {
    match first.checked_add(count) {
        Some(end) if count > 0 && end <= size => Ok(()),
        _ => Err(QueryError::OutOfRange { first, count, size }),
    }
}

/// Splits raw results, each query's `values` followed by its availability,
/// into each query's values, or `None` where it isn't available yet.
pub fn decode(raw: &[u64], values: usize) -> Vec<Option<Vec<u64>>> {
    raw.chunks_exact(values + 1)
        .map(|query| {
            let (results, availability) = query.split_at(values);
            (availability[0] != 0).then(|| results.to_vec())
        })
        .collect()
}

/// Splits raw results, each query's `values` followed by its status,
/// into each query's values and status, or `None` while the status is
/// 0: not ready. Negative statuses are failures.
pub(crate) fn decode_status(raw: &[u64], values: usize) -> Vec<Option<Vec<u64>>> {
    raw.chunks_exact(values + 1)
        .map(|query| (query[values] != 0).then(|| query.to_vec()))
        .collect()
}

/// Widens 32-bit results, each query's `values` followed by its status,
/// to the 64-bit words [`decode_status`] takes, sign-extending statuses.
pub(crate) fn widen_status_words(words: &[u32], values: usize) -> Vec<u64> {
    words
        .chunks_exact(values + 1)
        .flat_map(|query| {
            let status = i64::from(query[values].cast_signed()).cast_unsigned();
            query[..values]
                .iter()
                .map(|&value| u64::from(value))
                .chain(core::iter::once(status))
        })
        .collect()
}

/// How a queue family's timestamps count time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimestampClock {
    /// `timestampPeriod`: nanoseconds per tick.
    pub period_ns: f32,
    /// `timestampValidBits` of the queue family; higher bits are garbage.
    pub valid_bits: u32,
}

impl TimestampClock {
    /// Nanoseconds from `start` to `end`, across one wrap of the counter.
    pub fn elapsed_ns(&self, start: u64, end: u64) -> f64 {
        let mask = if self.valid_bits >= 64 {
            u64::MAX
        } else {
            (1 << self.valid_bits) - 1
        };
        let ticks = (end & mask).wrapping_sub(start & mask) & mask;
        ticks as f64 * f64::from(self.period_ns)
    }
}
