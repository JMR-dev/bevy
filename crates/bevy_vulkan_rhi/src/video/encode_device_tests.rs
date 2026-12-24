//! Device tests for H.264 encoding: a synthetic frame encoded as one IDR
//! picture with rate control disabled, its size read from a feedback
//! query, and the SPS and PPS read from the session parameters.

use ash::vk;

use super::encode_test_support::{
    bitstream, disabled_rate_control, encode_device, encode_fixture, encode_request, feedback_pool,
    nal_types, profile, Frame, BITSTREAM_SIZE,
};
use super::{video_capabilities, VideoCapabilities, VideoCodingControl, VideoEncode, VideoProfile};
use crate::commands::gate::assert_unmappable_while_pending;
use crate::commands::CommandError;
use crate::error::VulkanError;
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::test_fixture::{assert_refused, read, Fixture};

#[test]
#[ignore = "needs a Vulkan device"]
fn encodes_a_frame_as_an_h264_idr_picture() {
    let Some(test) = encode_device("encodes_a_frame_as_an_h264_idr_picture") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let headers = frame.parameters.encoded_h264(Some(0), Some(0)).unwrap();
    assert_eq!(nal_types(&headers), [7, 8], "{headers:02x?}");

    let feedback = feedback_pool(&test);
    frame.encode_with_feedback(&fixture, &feedback);

    // SAFETY: the finished submission reset the query first.
    let results = unsafe { feedback.results(0, 1) }.unwrap();
    let [offset, written, status] = results[0].as_deref().unwrap() else {
        panic!("three values: {results:?}");
    };
    assert_eq!(*status, 1, "VK_QUERY_RESULT_STATUS_COMPLETE_KHR");
    let bytes = read(&frame.output);
    let start = usize::try_from(*offset).unwrap();
    let end = start + usize::try_from(*written).unwrap();
    let encoded = &bytes[start..end];
    assert!(encoded.len() > 16, "{written} bytes");
    assert!(nal_types(encoded).contains(&5), "{:02x?}", &encoded[..16]);
    drop((frame, feedback, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_query_measures_one_encode() {
    let Some(test) = encode_device("a_query_measures_one_encode") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let encode = frame.encode(&slices);
    let feedback = feedback_pool(&test);
    fixture.run(|recorder| {
        frame.ready_source(recorder);
        // SAFETY: the session and the query are reset before any use, the
        // source is ready, and the refused encode records nothing.
        let second = unsafe {
            recorder.reset_queries(&feedback, 0, 1).unwrap();
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            recorder.begin_query(&feedback, 0, false).unwrap();
            recorder.encode_video(&encode).unwrap();
            recorder.encode_video(&encode)
        };
        assert!(
            matches!(
                second,
                Err(VulkanError::Query(QueryError::Invalid(
                    "a video query covers one encode or decode"
                )))
            ),
            "{second:?}"
        );
        // SAFETY: as above.
        unsafe { recorder.end_query(&feedback, 0) }.unwrap();
        recorder.end_video_coding().unwrap();
    });
    drop((frame, feedback, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn an_encodes_output_stays_unmapped_until_it_is_written() {
    let Some(test) = encode_device("an_encodes_output_stays_unmapped_until_it_is_written") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    assert_unmappable_while_pending(&test, &fixture.timeline, &[&frame.output], |recorder| {
        frame.record(recorder, None);
    });
    drop((frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn encodes_only_at_the_quality_level_of_the_parameters() {
    let Some(test) = encode_device("encodes_only_at_the_quality_level_of_the_parameters") else {
        return;
    };
    let caps = video_capabilities(&test.device, &profile()).unwrap();
    assert!(caps.encode.max_quality_levels > 1, "a level to change to");
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let encode = frame.encode(&slices);
    let level_one = VideoCodingControl {
        quality_level: Some(1),
        ..disabled_rate_control()
    };
    fixture.run(|recorder| {
        // SAFETY: the refused encode records nothing; the scope begun is
        // reset and ended.
        unsafe {
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&level_one).unwrap();
            let refused = recorder.encode_video(&encode);
            assert!(
                matches!(
                    refused,
                    Err(VulkanError::Command(CommandError::Invalid(
                        "encodes run at the quality level their parameters were made for"
                    )))
                ),
                "{refused:?}"
            );
        }
        recorder.end_video_coding().unwrap();
    });
    drop((frame, fixture));
    test.finish();
}

fn invalid<T>(result: Result<T, VulkanError>) -> bool {
    matches!(result, Err(VulkanError::Command(CommandError::Invalid(_))))
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_encodes_the_rules_forbid() {
    let Some(test) = encode_device("refuses_encodes_the_rules_forbid") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let caps: VideoCapabilities = video_capabilities(&test.device, &profile()).unwrap();
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let encode = frame.encode(&slices);
    let misaligned = VideoEncode {
        dst_offset: 1,
        dst_range: BITSTREAM_SIZE - caps.min_bitstream_buffer_size_alignment,
        ..encode
    };
    let another = test.another_device_with(&encode_request());
    let foreign = Fixture::on(&another);
    let their_output = bitstream(&foreign);
    let elsewhere = VideoEncode {
        dst: &their_output,
        ..encode
    };
    let not_ours = CommandError::Invalid("the buffer is from another device");
    let too_good = VideoCodingControl {
        quality_level: Some(caps.encode.max_quality_levels),
        ..VideoCodingControl::default()
    };
    fixture.run(|recorder| {
        // SAFETY: each refused call records nothing; the scope begun is
        // reset and ended.
        unsafe {
            let outside = recorder.encode_video(&encode);
            assert!(matches!(
                outside,
                Err(VulkanError::Command(CommandError::NotActive(_)))
            ));
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            assert!(invalid(recorder.encode_video(&misaligned)));
            assert_refused(recorder.encode_video(&elsewhere), not_ours);
            assert!(matches!(
                recorder.control_video_coding(&too_good),
                Err(VulkanError::Command(CommandError::OverLimit { .. }))
            ));
        }
        recorder.end_video_coding().unwrap();
    });
    drop((frame, fixture, their_output, foreign, another));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn query_pools_check_their_video_profile() {
    let Some(test) = encode_device("query_pools_check_their_video_profile") else {
        return;
    };
    let written = vk::VideoEncodeFeedbackFlagsKHR::BITSTREAM_BYTES_WRITTEN;
    let undefined = vk::VideoEncodeFeedbackFlagsKHR::from_raw(1 << 20);
    let make = |kind| QueryPool::new(&test.device, "refused", kind, 1).map(drop);
    let unsupported = make(QueryKind::VideoEncodeFeedback {
        profile: profile(),
        flags: written | undefined,
    });
    assert!(
        matches!(
            unsupported,
            Err(VulkanError::Query(QueryError::Invalid(
                "the encode profile doesn't report all the feedback asked for"
            )))
        ),
        "{unsupported:?}"
    );
    let two_depths = VideoProfile {
        luma_bit_depth: vk::VideoComponentBitDepthFlagsKHR::TYPE_8
            | vk::VideoComponentBitDepthFlagsKHR::TYPE_10,
        ..profile()
    };
    for kind in [
        QueryKind::VideoEncodeFeedback {
            profile: two_depths,
            flags: written,
        },
        QueryKind::ResultStatusOnly {
            profile: two_depths,
        },
    ] {
        let malformed = make(kind);
        assert!(
            matches!(
                malformed,
                Err(VulkanError::Command(CommandError::Invalid(
                    "profiles name one chroma subsampling and one depth per component"
                )))
            ),
            "{malformed:?}"
        );
    }
    drop(feedback_pool(&test));
    test.finish();
}
