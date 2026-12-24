//! Device tests for the H.264 encoder's limits: encodes with more slices
//! than it takes, a QP that doesn't suit the rate control, or a need for
//! reference pictures are refused.

use alloc::vec::Vec;

use ash::vk::native::StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_P as SLICE_P;

use super::encode_test_support::{
    disabled_rate_control, encode_device, encode_fixture, Frame, SIDE,
};
use super::h264_test_sets::{idr_picture, intra_slice, no_references};
use super::{H264Slice, VideoCodingControl, VideoEncode, VideoEncodeCodec};
use crate::commands::CommandError;
use crate::error::VulkanError;

/// More slices than the frame has macroblocks.
const TOO_MANY: u32 = SIDE * SIDE / 256 + 44;

fn command_error(result: Result<(), VulkanError>) -> CommandError {
    match result {
        Err(VulkanError::Command(error)) => error,
        other => panic!("refused by a check: {other:?}"),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_slices_the_h264_encoder_cannot_take() {
    let Some(test) = encode_device("refuses_slices_the_h264_encoder_cannot_take") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let [slice] = frame.slices();
    let many: Vec<H264Slice<'_>> = (0..TOO_MANY).map(|_| slice).collect();
    // H.264 QPs for 8-bit pictures end at 51.
    let coarse = [H264Slice {
        constant_qp: 52,
        ..slice
    }];
    let default_rate_control = VideoCodingControl {
        reset: true,
        ..VideoCodingControl::default()
    };
    fixture.run(|recorder| {
        // SAFETY: each refused encode records nothing; the scope begun is
        // reset and ended.
        unsafe {
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            let refused = command_error(recorder.encode_video(&frame.encode(&many)));
            assert!(
                matches!(
                    refused,
                    CommandError::OverLimit {
                        what: "maxSliceCount",
                        value: TOO_MANY,
                        ..
                    }
                ),
                "{refused:?}"
            );
            let refused = command_error(recorder.encode_video(&frame.encode(&coarse)));
            assert!(
                matches!(
                    refused,
                    CommandError::Invalid(
                        "with rate control disabled, slice QPs are from minQp to maxQp"
                    )
                ),
                "{refused:?}"
            );
            recorder
                .control_video_coding(&default_rate_control)
                .unwrap();
            let refused = command_error(recorder.encode_video(&frame.encode(&[slice])));
            assert!(
                matches!(
                    refused,
                    CommandError::Invalid("slice QPs are 0 unless rate control is disabled")
                ),
                "{refused:?}"
            );
        }
        recorder.end_video_coding().unwrap();
    });
    drop((frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pictures_that_need_a_reference() {
    let Some(test) = encode_device("refuses_pictures_that_need_a_reference") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let mut inter = intra_slice();
    inter.slice_type = SLICE_P;
    let inter = [H264Slice {
        header: &inter,
        ..slices[0]
    }];
    let mut lists = no_references();
    lists.RefPicList0[0] = 0;
    let mut picture = idr_picture(false);
    picture.pRefLists = &raw const lists;
    let encode = frame.encode(&slices);
    let listed = VideoEncode {
        codec: VideoEncodeCodec::H264 {
            picture: &picture,
            slices: &slices,
            setup: None,
        },
        ..encode
    };
    let refusals = [
        (
            frame.encode(&inter),
            "encodes have no reference pictures, so every slice is an I slice",
        ),
        (
            listed,
            "encodes have no reference pictures, so reference lists name none",
        ),
    ];
    fixture.run(|recorder| {
        // SAFETY: each refused encode records nothing, `lists` outlives
        // the calls, and the scope begun is reset and ended.
        unsafe {
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            for (encode, expected) in &refusals {
                let refused = command_error(recorder.encode_video(encode));
                assert!(
                    matches!(refused, CommandError::Invalid(reason) if reason == *expected),
                    "{refused:?}"
                );
            }
        }
        recorder.end_video_coding().unwrap();
    });
    drop((frame, fixture));
    test.finish();
}
