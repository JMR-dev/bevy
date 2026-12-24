//! Device tests that video coding refuses sessions, pictures and bitstream
//! buffers made on another device.

use ash::vk;

use super::decode_device_tests::{self, aligned_size, intra_desc, output};
use super::device_tests::{
    decode_fixture, decode_fixture_on, decode_profile, dpb_picture, empty_parameters, session_desc,
    video_device, video_request, RESET,
};
use super::encode_test_support::{
    self, disabled_rate_control, encode_device, encode_fixture, encode_request, Frame,
};
use super::h264_test_sets::idr_decode_picture;
use super::{
    video_capabilities, VideoDecode, VideoDecodeCodec, VideoEncode, VideoPicture,
    VideoReferenceSlot, VideoSession,
};
use crate::commands::{CommandError, CommandPool};
use crate::test_fixture::{assert_refused, Fixture};

const BUFFER: CommandError = CommandError::Invalid("the buffer is from another device");
const PICTURE: CommandError = CommandError::Invalid("the picture is from another device");
const SESSION: CommandError = CommandError::Invalid("the session is from another device");

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn decoding_refuses_another_devices_session_picture_and_bitstream() {
    let name = "decoding_refuses_another_devices_session_picture_and_bitstream";
    let Some(test) = video_device(name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let another = test.another_device_with(&video_request());
    let (own, foreign) = (decode_fixture(&test), decode_fixture_on(&another));
    let [session, their_session] = [&own, &foreign]
        .map(|fixture| VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap());
    let parameters = empty_parameters(&session);
    let intra = intra_desc(desc);
    let intra_session = VideoSession::new(&own.allocator, &own.timeline, &intra).unwrap();
    let intra_parameters = empty_parameters(&intra_session);
    let (their_image, their_view) = dpb_picture(&foreign, &desc);
    let whole = |view| VideoPicture {
        view,
        coded_offset: vk::Offset2D::default(),
        coded_extent: desc.max_coded_extent,
        base_array_layer: 0,
    };
    let their_slot = VideoReferenceSlot {
        slot_index: -1,
        picture: Some(whole(&their_view)),
    };
    let usage = vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR;
    let (image, view) = output(&own, &intra, usage);
    let size = aligned_size(&caps);
    let their_bitstream = decode_device_tests::bitstream(&foreign, size);
    let picture = idr_decode_picture(false);
    let decode = VideoDecode {
        src: &their_bitstream,
        src_offset: 0,
        src_range: size,
        dst: whole(&view),
        codec: VideoDecodeCodec::H264 {
            picture: &picture,
            slice_offsets: &[0],
            setup: None,
        },
    };
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let begun = recorder.begin_video_coding(&their_session, None, &[], None);
        assert_refused(begun, SESSION);
        let begun = recorder.begin_video_coding(&session, Some(&parameters), &[their_slot], None);
        assert_refused(begun, PICTURE);
        recorder
            .begin_video_coding(&intra_session, Some(&intra_parameters), &[], None)
            .unwrap();
        recorder.control_video_coding(&RESET).unwrap();
        assert_refused(recorder.decode_video(&decode), BUFFER);
    }
    recorder.end_video_coding().unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, view, image, intra_parameters, intra_session));
    drop((parameters, session, own));
    drop((their_bitstream, their_view, their_image, their_session));
    drop((foreign, another));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn encoding_refuses_another_devices_bitstream() {
    let Some(test) = encode_device("encoding_refuses_another_devices_bitstream") else {
        return;
    };
    let another = test.another_device_with(&encode_request());
    let (own, foreign) = (encode_fixture(&test), Fixture::on(&another));
    let frame = Frame::new(&test, &own);
    let slices = frame.slices();
    let their_bitstream = encode_test_support::bitstream(&foreign);
    let encode = VideoEncode {
        dst: &their_bitstream,
        ..frame.encode(&slices)
    };
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and the refusal records nothing.
    unsafe {
        recorder
            .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
            .unwrap();
        recorder
            .control_video_coding(&disabled_rate_control())
            .unwrap();
        assert_refused(recorder.encode_video(&encode), BUFFER);
    }
    recorder.end_video_coding().unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, frame, own, their_bitstream, foreign, another));
    test.finish();
}
