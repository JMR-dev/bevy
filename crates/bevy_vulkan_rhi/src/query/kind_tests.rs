//! Unit tests for query kinds, ranges, results and timestamp arithmetic.

use ash::vk;

use super::kind::check_stream_support;
use super::kind::{
    check_kind, check_range, decode, decode_status, widen_status_words, QueryFeatures, QueryKind,
    TimestampClock,
};
use super::QueryError;
use crate::video::{VideoCodec, VideoProfile};

const STATS: vk::QueryPipelineStatisticFlags = vk::QueryPipelineStatisticFlags::from_raw(
    vk::QueryPipelineStatisticFlags::VERTEX_SHADER_INVOCATIONS.as_raw()
        | vk::QueryPipelineStatisticFlags::COMPUTE_SHADER_INVOCATIONS.as_raw(),
);

#[test]
fn each_kind_names_its_type_and_value_count() {
    let kinds = [
        (QueryKind::Occlusion, vk::QueryType::OCCLUSION, 1),
        (
            QueryKind::PipelineStatistics(STATS),
            vk::QueryType::PIPELINE_STATISTICS,
            2,
        ),
        (QueryKind::Timestamp, vk::QueryType::TIMESTAMP, 1),
        (
            QueryKind::TransformFeedbackStream,
            vk::QueryType::TRANSFORM_FEEDBACK_STREAM_EXT,
            2,
        ),
        (
            QueryKind::AccelerationStructureCompactedSize,
            vk::QueryType::ACCELERATION_STRUCTURE_COMPACTED_SIZE_KHR,
            1,
        ),
    ];
    for (kind, raw, values) in kinds {
        assert_eq!((kind.raw(), kind.values()), (raw, values), "{kind:?}");
    }
}

#[test]
fn kinds_need_their_features() {
    let none = QueryFeatures::default();
    assert_eq!(check_kind(QueryKind::Occlusion, &none), Ok(()));
    assert_eq!(check_kind(QueryKind::Timestamp, &none), Ok(()));
    assert_eq!(
        check_kind(QueryKind::PipelineStatistics(STATS), &none),
        Err(QueryError::FeatureNotEnabled("pipelineStatisticsQuery"))
    );
    assert_eq!(
        check_kind(QueryKind::TransformFeedbackStream, &none),
        Err(QueryError::FeatureNotEnabled("transformFeedback"))
    );
    assert_eq!(
        check_kind(QueryKind::AccelerationStructureSize, &none),
        Err(QueryError::FeatureNotEnabled("accelerationStructure"))
    );
    let all = QueryFeatures {
        pipeline_statistics: true,
        transform_feedback: true,
        acceleration_structure: true,
        ..QueryFeatures::default()
    };
    assert_eq!(
        check_kind(QueryKind::PipelineStatistics(STATS), &all),
        Ok(())
    );
    let empty = QueryKind::PipelineStatistics(vk::QueryPipelineStatisticFlags::empty());
    assert!(matches!(
        check_kind(empty, &all),
        Err(QueryError::Invalid(_))
    ));
    let mesh =
        QueryKind::PipelineStatistics(vk::QueryPipelineStatisticFlags::MESH_SHADER_INVOCATIONS_EXT);
    assert!(matches!(
        check_kind(mesh, &all),
        Err(QueryError::Invalid(_))
    ));
}

#[test]
fn newer_structure_queries_need_ray_tracing_maintenance1() {
    let first = QueryFeatures {
        acceleration_structure: true,
        ..QueryFeatures::default()
    };
    let maintained = QueryFeatures {
        ray_tracing_maintenance1: true,
        ..first
    };
    for kind in [
        QueryKind::AccelerationStructureCompactedSize,
        QueryKind::AccelerationStructureSerializationSize,
    ] {
        assert_eq!(check_kind(kind, &first), Ok(()), "{kind:?}");
    }
    for kind in [
        QueryKind::AccelerationStructureSize,
        QueryKind::AccelerationStructureSerializationBottomLevelPointers,
    ] {
        assert_eq!(
            check_kind(kind, &first),
            Err(QueryError::FeatureNotEnabled("rayTracingMaintenance1")),
            "{kind:?}"
        );
        assert_eq!(check_kind(kind, &maintained), Ok(()), "{kind:?}");
    }
}

#[test]
fn stream_queries_need_a_device_that_has_them() {
    let stream = QueryKind::TransformFeedbackStream;
    let missing = Err(QueryError::Invalid(
        "the device has no transform feedback stream queries",
    ));
    assert_eq!(check_stream_support(stream, false), missing);
    assert_eq!(check_stream_support(stream, true), Ok(()));
    assert_eq!(check_stream_support(QueryKind::Occlusion, false), Ok(()));
}

#[test]
fn ranges_stay_within_the_pool() {
    assert_eq!(check_range(0, 4, 4), Ok(()));
    assert_eq!(check_range(3, 1, 4), Ok(()));
    let past = QueryError::OutOfRange {
        first: 3,
        count: 2,
        size: 4,
    };
    assert_eq!(check_range(3, 2, 4), Err(past));
    assert!(check_range(0, 0, 4).is_err());
    assert!(check_range(u32::MAX, 2, 4).is_err());
}

#[test]
fn results_are_split_by_availability() {
    // Two queries of two values each, followed by their availability.
    let raw = [10, 20, 1, 30, 40, 0];
    assert_eq!(decode(&raw, 2), vec![Some(vec![10, 20]), None]);
    assert!(decode(&[], 1).is_empty());
}

#[test]
fn elapsed_time_masks_and_wraps_the_valid_bits() {
    let clock = TimestampClock {
        period_ns: 2.0,
        valid_bits: 8,
    };
    assert_eq!(clock.elapsed_ns(10, 30), 40.0);
    assert_eq!(clock.elapsed_ns(250, 4), 20.0, "wraps past 2^8");
    assert_eq!(
        clock.elapsed_ns(0x1_05, 0x1_07),
        4.0,
        "ignores bits past the valid ones"
    );
    let full = TimestampClock {
        period_ns: 1.0,
        valid_bits: 64,
    };
    assert_eq!(full.elapsed_ns(u64::MAX, 1), 2.0);
}

#[test]
fn micromap_queries_need_micromaps() {
    let kinds = [
        (
            QueryKind::MicromapCompactedSize,
            vk::QueryType::MICROMAP_COMPACTED_SIZE_EXT,
        ),
        (
            QueryKind::MicromapSerializationSize,
            vk::QueryType::MICROMAP_SERIALIZATION_SIZE_EXT,
        ),
    ];
    let structures_only = QueryFeatures {
        acceleration_structure: true,
        ..QueryFeatures::default()
    };
    let micromaps = QueryFeatures {
        micromap: true,
        ..QueryFeatures::default()
    };
    for (kind, raw) in kinds {
        assert_eq!(kind.raw(), raw);
        assert_eq!(kind.values(), 1);
        assert!(check_kind(kind, &structures_only).is_err());
        assert_eq!(check_kind(kind, &micromaps), Ok(()));
    }
}

#[test]
fn mesh_queries_need_mesh_shader_queries() {
    let generated = QueryKind::MeshPrimitivesGenerated;
    assert_eq!(
        generated.raw(),
        vk::QueryType::MESH_PRIMITIVES_GENERATED_EXT
    );
    assert_eq!(generated.values(), 1);
    let statistics = QueryFeatures {
        pipeline_statistics: true,
        ..QueryFeatures::default()
    };
    let mesh = QueryFeatures {
        mesh_queries: true,
        ..statistics
    };
    assert_eq!(
        check_kind(generated, &statistics),
        Err(QueryError::FeatureNotEnabled("meshShaderQueries"))
    );
    assert_eq!(check_kind(generated, &mesh), Ok(()));
    let invocations = vk::QueryPipelineStatisticFlags::TASK_SHADER_INVOCATIONS_EXT
        | vk::QueryPipelineStatisticFlags::MESH_SHADER_INVOCATIONS_EXT;
    let counters = QueryKind::PipelineStatistics(STATS | invocations);
    assert_eq!(counters.values(), 4);
    assert!(check_kind(counters, &statistics).is_err());
    assert_eq!(check_kind(counters, &mesh), Ok(()));
}

fn feedback(flags: vk::VideoEncodeFeedbackFlagsKHR) -> QueryKind {
    let profile = VideoProfile::new(VideoCodec::EncodeH264 {
        profile_idc: vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH,
    });
    QueryKind::VideoEncodeFeedback { profile, flags }
}

fn decode_profile() -> VideoProfile {
    VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE,
    })
}

#[test]
fn result_status_queries_report_only_a_status() {
    let profile = decode_profile();
    let kind = QueryKind::ResultStatusOnly { profile };
    assert_eq!(kind.raw(), vk::QueryType::RESULT_STATUS_ONLY_KHR);
    assert_eq!(kind.values(), 0);
    assert!(kind.reports_status());
    assert_eq!(kind.video_profile(), Some(profile));
    let encode = feedback(vk::VideoEncodeFeedbackFlagsKHR::BITSTREAM_BYTES_WRITTEN);
    assert!(encode.video_profile().is_some());
    assert_eq!(QueryKind::Occlusion.video_profile(), None);
    let video = QueryFeatures {
        video_queue: true,
        ..QueryFeatures::default()
    };
    assert_eq!(check_kind(kind, &video), Ok(()));
    assert_eq!(
        check_kind(kind, &QueryFeatures::default()),
        Err(QueryError::FeatureNotEnabled("VK_KHR_video_queue"))
    );
    let failed = (-1_i64).cast_unsigned();
    assert_eq!(
        decode_status(&[1, 0, failed], 0),
        [Some(vec![1]), None, Some(vec![failed])]
    );
}

#[test]
fn encode_feedback_reports_its_flags_and_a_status() {
    use vk::VideoEncodeFeedbackFlagsKHR as F;
    let kind = feedback(F::BITSTREAM_BUFFER_OFFSET | F::BITSTREAM_BYTES_WRITTEN);
    assert_eq!(kind.raw(), vk::QueryType::VIDEO_ENCODE_FEEDBACK_KHR);
    assert_eq!(kind.values(), 2);
    assert!(kind.reports_status());
    assert!(!QueryKind::Occlusion.reports_status());
    let encoding = QueryFeatures {
        video_encode: true,
        ..QueryFeatures::default()
    };
    assert_eq!(check_kind(kind, &encoding), Ok(()));
    assert_eq!(
        check_kind(kind, &QueryFeatures::default()),
        Err(QueryError::FeatureNotEnabled("VK_KHR_video_encode_queue"))
    );
    assert!(matches!(
        check_kind(feedback(F::empty()), &encoding),
        Err(QueryError::Invalid(_))
    ));
    let decoding = QueryKind::VideoEncodeFeedback {
        profile: decode_profile(),
        flags: F::BITSTREAM_BYTES_WRITTEN,
    };
    assert_eq!(
        check_kind(decoding, &encoding),
        Err(QueryError::Invalid(
            "encode feedback queries take an encode profile"
        ))
    );
}

#[test]
fn status_words_widen_with_signed_statuses() {
    let failed = (-1_i32).cast_unsigned();
    let words = [0, 297, 1, 5, 6, failed];
    assert_eq!(
        widen_status_words(&words, 2),
        [0, 297, 1, 5, 6, (-1_i64).cast_unsigned()]
    );
}

#[test]
fn status_results_keep_their_status_and_wait_while_it_is_zero() {
    let failed = (-1_i64).cast_unsigned();
    let raw = [5, 10, 1, 7, 9, 0, 3, 4, failed];
    assert_eq!(
        decode_status(&raw, 2),
        [Some(vec![5, 10, 1]), None, Some(vec![3, 4, failed])]
    );
}

#[test]
fn result_status_pools_need_a_family_that_supports_them() {
    use super::kind::check_status_families;
    let refused = Err(QueryError::Invalid(
        "no queue family supports result status queries",
    ));
    assert_eq!(check_status_families([]), refused);
    assert_eq!(check_status_families([false, false]), refused);
    assert_eq!(check_status_families([false, true, false]), Ok(()));
}
