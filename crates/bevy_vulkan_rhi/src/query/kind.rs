//! Query kinds, their requirements and results, without Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::QueryError;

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
    /// Bottom-level pointers in a serialized top-level structure.
    AccelerationStructureSerializationBottomLevelPointers,
    /// An acceleration structure's size.
    AccelerationStructureSize,
    /// A micromap's size after compaction.
    MicromapCompactedSize,
    /// A micromap's serialized size.
    MicromapSerializationSize,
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
    /// `micromap`, with `VK_EXT_opacity_micromap`.
    pub micromap: bool,
}

/// The pipeline statistics core Vulkan defines. Mesh shading and vendor
/// counters come with the slices that wrap them.
const CORE_STATISTICS: vk::QueryPipelineStatisticFlags =
    vk::QueryPipelineStatisticFlags::from_raw(0x7ff);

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
        }
    }

    /// How many values one query produces.
    pub fn values(self) -> usize {
        match self {
            Self::PipelineStatistics(flags) => flags.as_raw().count_ones() as usize,
            Self::TransformFeedbackStream => 2,
            _ => 1,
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

/// Checks the device can make pools of `kind`.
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
        _ => require(features.acceleration_structure, "accelerationStructure"),
    }
}

fn require(enabled: bool, feature: &'static str) -> Result<(), QueryError> {
    if enabled {
        Ok(())
    } else {
        Err(QueryError::FeatureNotEnabled(feature))
    }
}

fn check_statistics(
    flags: vk::QueryPipelineStatisticFlags,
    features: &QueryFeatures,
) -> Result<(), QueryError> {
    if !features.pipeline_statistics {
        return Err(QueryError::FeatureNotEnabled("pipelineStatisticsQuery"));
    }
    if flags.is_empty() || !CORE_STATISTICS.contains(flags) {
        return Err(QueryError::Invalid(
            "pipeline statistics name one or more core counters",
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
