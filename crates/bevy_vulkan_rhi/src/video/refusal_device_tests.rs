//! Device tests for the codecs, usages, pictures and queries video coding
//! refuses, each with the exact error.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::capabilities::family_video;
use super::decode_device_tests::{output, status_pool, OUTPUT_USAGE};
use super::device_tests::{
    decode_fixture, decode_profile, empty_parameters, session_desc, video_device, RESET,
};
use super::encode_test_support::{
    disabled_rate_control, encode_device, encode_fixture, profile as encode_profile, whole_picture,
    Frame, BITSTREAM_SIZE, SIDE,
};
use super::h264_test_sets::idr_encode_reference;
use super::picture_device_tests::plain_view;
use super::round_trip_device_tests::{ready_dpb, round_trip_device, upload_bitstream, Decoder};
use super::{
    video_capabilities, VideoCodingControl, VideoDecode, VideoDecodeCodec, VideoEncode,
    VideoEncodeCodec, VideoPicture, VideoProfile, VideoRateControl, VideoRateLayer,
    VideoReferenceSlot, VideoSession, VideoSessionDesc, VideoSetup,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, CommandRecorder};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{skip, TestDevice};

const NEEDS_ENCODE: CommandError =
    CommandError::Invalid("rate control, quality levels and encodes need an encode session");
const NO_SLICES: &str = "a picture has slices, each starting inside its bitstream range";
const BITSTREAMS: &str = "bitstreams are aligned, non-empty ranges of their buffer";
const EXTENTS: &str = "pictures are within the session's coded extents";
const SETUP: &str = "sessions with DPB slots set one of them up each operation; others set none up";

/// Records `body` in a coding scope of `decoder`'s session, once reset.
fn in_decode_scope(
    recorder: &mut CommandRecorder<'_>,
    decoder: &Decoder,
    body: impl FnOnce(&mut CommandRecorder<'_>),
) {
    // SAFETY: the session is reset before anything else.
    unsafe {
        recorder
            .begin_video_coding(&decoder.session, Some(&decoder.parameters), &[], None)
            .unwrap();
        recorder.control_video_coding(&RESET).unwrap();
    }
    body(recorder);
    recorder.end_video_coding().unwrap();
}

/// Records `body` in a coding scope of `frame`'s session, once reset with
/// rate control disabled.
fn in_encode_scope(
    recorder: &mut CommandRecorder<'_>,
    frame: &Frame,
    body: impl FnOnce(&mut CommandRecorder<'_>),
) {
    // SAFETY: the session is reset before anything else.
    unsafe {
        recorder
            .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
            .unwrap();
        recorder
            .control_video_coding(&disabled_rate_control())
            .unwrap();
    }
    body(recorder);
    recorder.end_video_coding().unwrap();
}

fn video_buffer(
    fixture: &Fixture,
    size: u64,
    usage: vk::BufferUsageFlags,
    profile: VideoProfile,
) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "video",
        size,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::for_video(&fixture.allocator, &desc, &[profile]).unwrap()
}

/// `picture`, `wider` texels wider.
fn widened(picture: VideoPicture<'_>, wider: u32) -> VideoPicture<'_> {
    let mut picture = picture;
    picture.coded_extent.width += wider;
    picture
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_refuse_unfit_bitstreams_and_outputs() {
    let name = "decodes_refuse_unfit_bitstreams_and_outputs";
    let Some(test) = round_trip_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(name, &test, &fixture) else {
        return;
    };
    let (src, range) = upload_bitstream(&test, &fixture, &[0]);
    let write_only = vk::BufferUsageFlags::VIDEO_DECODE_DST_KHR;
    let unread = video_buffer(&fixture, range, write_only, decode_profile());
    let plain = plain_view(&fixture);
    let good = decoder.decode(&src, range, &[0]);
    let past_end = [u32::try_from(range).unwrap()];
    let sliced = |offsets| decoder.decode(&src, range, offsets);
    let to = |dst| VideoDecode { dst, ..good };
    let cases = [
        (sliced(&[]), CommandError::Invalid(NO_SLICES)),
        (sliced(&past_end), CommandError::Invalid(NO_SLICES)),
        (
            VideoDecode {
                src: &unread,
                ..good
            },
            CommandError::MissingUsage("VIDEO_DECODE_SRC_KHR"),
        ),
        (
            VideoDecode {
                src_offset: 1,
                ..good
            },
            CommandError::Invalid(BITSTREAMS),
        ),
        (to(widened(good.dst, 16)), CommandError::Invalid(EXTENTS)),
        (
            to(whole_picture(&plain)),
            CommandError::Invalid("pictures have the session's format for their use"),
        ),
    ];
    fixture.run(|recorder| {
        in_decode_scope(recorder, &decoder, |recorder| {
            for (decode, expected) in cases {
                // SAFETY: the decode is refused, so it records nothing.
                assert_refused(unsafe { recorder.decode_video(&decode) }, expected);
            }
        });
    });
    drop((decoder, src, unread, plain, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_refuse_setups_their_session_cant_take() {
    let name = "decodes_refuse_setups_their_session_cant_take";
    let Some(test) = round_trip_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(name, &test, &fixture) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let separate = VideoSessionDesc {
        picture_format: decoder.view.format(),
        max_coded_extent: vk::Extent2D {
            width: SIDE,
            height: SIDE,
        },
        ..session_desc(&test, &caps)
    };
    let (_image, other) = output(&fixture, &separate, OUTPUT_USAGE);
    let (src, range) = upload_bitstream(&test, &fixture, &[0]);
    let good = decoder.decode(&src, range, &[0]);
    let VideoDecodeCodec::H264 {
        picture,
        slice_offsets,
        setup: Some(setup),
    } = good.codec
    else {
        panic!("the decoder keeps its picture");
    };
    let set_up = |setup| VideoDecode {
        codec: VideoDecodeCodec::H264 {
            picture,
            slice_offsets,
            setup,
        },
        ..good
    };
    let past_slots = VideoSetup {
        slot_index: 1,
        ..setup
    };
    let too_wide = VideoSetup {
        picture: widened(setup.picture, 16),
        ..setup
    };
    let mut cases = vec![
        (set_up(None), SETUP),
        (set_up(Some(past_slots)), SETUP),
        (set_up(Some(too_wide)), EXTENTS),
    ];
    let distinct = vk::VideoDecodeCapabilityFlagsKHR::DPB_AND_OUTPUT_DISTINCT;
    if !caps.decode_flags.contains(distinct) {
        let apart = VideoDecode {
            dst: whole_picture(&other),
            ..good
        };
        let why =
            "decode outputs coincide with or differ from their setup picture as the device allows";
        cases.push((apart, why));
    }
    fixture.run(|recorder| {
        in_decode_scope(recorder, &decoder, |recorder| {
            for (decode, expected) in cases {
                // SAFETY: the decode is refused, so it records nothing.
                let refused = unsafe { recorder.decode_video(&decode) };
                assert_refused(refused, CommandError::Invalid(expected));
            }
        });
    });
    drop((decoder, other, src, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_and_encodes_need_sessions_of_their_own() {
    let name = "decodes_and_encodes_need_sessions_of_their_own";
    let Some(test) = round_trip_device(name) else {
        return;
    };
    let decodes = decode_fixture(&test);
    let encodes = encode_fixture(&test);
    let Some(decoder) = Decoder::new(name, &test, &decodes) else {
        return;
    };
    let (src, range) = upload_bitstream(&test, &decodes, &[0]);
    let decode = decoder.decode(&src, range, &[0]);
    let frame = Frame::new(&test, &encodes);
    let slices = frame.slices();
    let encode = frame.encode(&slices);
    let level = VideoCodingControl {
        quality_level: Some(0),
        ..VideoCodingControl::default()
    };
    decodes.run(|recorder| {
        let rate_control = disabled_rate_control().rate_control;
        // SAFETY: the scope is refused before it records.
        let begun = unsafe {
            recorder.begin_video_coding(
                &decoder.session,
                Some(&decoder.parameters),
                &[],
                rate_control.as_ref(),
            )
        };
        assert_refused(begun, NEEDS_ENCODE);
        in_decode_scope(recorder, &decoder, |recorder| {
            // SAFETY: each call is refused before it records.
            unsafe {
                assert_refused(recorder.encode_video(&encode), NEEDS_ENCODE);
                assert_refused(recorder.control_video_coding(&level), NEEDS_ENCODE);
            }
        });
    });
    encodes.run(|recorder| {
        // SAFETY: the session is reset first, and the refused decode
        // records nothing.
        unsafe {
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            assert_refused(
                recorder.decode_video(&decode),
                CommandError::Invalid("decodes use an H.264 decode session"),
            );
        }
        recorder.end_video_coding().unwrap();
    });
    drop((decoder, src, frame, decodes, encodes));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_query_covers_one_decode() {
    let name = "a_query_covers_one_decode";
    let Some(test) = round_trip_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(name, &test, &fixture) else {
        return;
    };
    let Some(status) = status_pool(name, &test, &fixture) else {
        return;
    };
    let (src, range) = upload_bitstream(&test, &fixture, &[0]);
    let decode = decoder.decode(&src, range, &[0]);
    let mut pool = CommandPool::new(&fixture.timeline, "decodes").unwrap();
    let mut recorder = pool.begin().unwrap();
    let slots = [VideoReferenceSlot {
        slot_index: -1,
        picture: Some(whole_picture(&decoder.view)),
    }];
    // SAFETY: the DPB picture is readied and the session and query reset
    // before any use, and the list, whose bitstream holds no slice, is
    // never submitted.
    let second = unsafe {
        ready_dpb(&mut recorder, &decoder.image);
        recorder.reset_queries(&status, 0, 1).unwrap();
        recorder
            .begin_video_coding(&decoder.session, Some(&decoder.parameters), &slots, None)
            .unwrap();
        recorder.control_video_coding(&RESET).unwrap();
        recorder.begin_query(&status, 0, false).unwrap();
        recorder.decode_video(&decode).unwrap();
        recorder.decode_video(&decode)
    };
    assert_refused(
        second,
        QueryError::Invalid("a video query covers one encode or decode"),
    );
    // SAFETY: as above.
    unsafe { recorder.end_query(&status, 0) }.unwrap();
    recorder.end_video_coding().unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, status, src, decoder, fixture));
    test.finish();
}

/// Slots a scope of `session`, whose one slot holds pictures like
/// `picture`, can't bind, and why.
fn unfit_slots(picture: VideoPicture<'_>) -> [(Vec<VideoReferenceSlot<'_>>, &'static str); 3] {
    let slot = |slot_index, picture| VideoReferenceSlot {
        slot_index,
        picture,
    };
    let named_once = "active slots are the session's, each named once";
    [
        (vec![slot(1, None)], named_once),
        (vec![slot(0, None), slot(0, None)], named_once),
        (vec![slot(-1, Some(widened(picture, 16)))], EXTENTS),
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn scopes_refuse_what_their_session_wasnt_made_for() {
    let name = "scopes_refuse_what_their_session_wasnt_made_for";
    let Some(test) = round_trip_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(name, &test, &fixture) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let other = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let others = empty_parameters(&other);
    let session = &decoder.session;
    let own = Some(&decoder.parameters);
    fixture.run(|recorder| {
        // SAFETY: each call is refused before it records.
        unsafe {
            assert_refused(
                recorder.begin_video_coding(session, Some(&others), &[], None),
                CommandError::Invalid("video coding uses parameters made for its session"),
            );
            for (slots, expected) in unfit_slots(whole_picture(&decoder.view)) {
                let begun = recorder.begin_video_coding(session, own, &slots, None);
                assert_refused(begun, CommandError::Invalid(expected));
            }
        }
        in_decode_scope(recorder, &decoder, |recorder| {
            // SAFETY: the control is refused before it records.
            let nothing = unsafe { recorder.control_video_coding(&VideoCodingControl::default()) };
            assert_refused(
                nothing,
                CommandError::Invalid("a video coding control changes something"),
            );
        });
    });
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let graphics = Fixture::new(&test);
    graphics.run(|recorder| {
        // SAFETY: each scope is refused before it records, and the query is
        // reset before it begins.
        unsafe {
            assert_refused(
                recorder.begin_video_coding(session, own, &[], None),
                CommandError::Invalid("video coding records on the session's queue family"),
            );
            recorder.reset_queries(&occlusion, 0, 1).unwrap();
            recorder.begin_query(&occlusion, 0, false).unwrap();
            assert_refused(
                recorder.begin_video_coding(session, own, &[], None),
                QueryError::StillActive(1),
            );
            recorder.end_query(&occlusion, 0).unwrap();
        }
    });
    drop((occlusion, graphics, others, other, decoder, fixture));
    test.finish();
}

/// A pool of two status queries for encodes or decodes.
fn two_statuses(test: &TestDevice, decodes: bool) -> Arc<QueryPool> {
    let profile = if decodes {
        decode_profile()
    } else {
        encode_profile()
    };
    let kind = QueryKind::ResultStatusOnly { profile };
    QueryPool::new(&test.device, "statuses", kind, 2).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn scopes_refuse_queries_that_dont_cover_their_coding() {
    let name = "scopes_refuse_queries_that_dont_cover_their_coding";
    let Some(test) = video_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    if status_pool(name, &test, &fixture).is_none() {
        return;
    }
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let ours = two_statuses(&test, true);
    let encodes = two_statuses(&test, false);
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let their_scope = "video queries begin in a scope coding their profile";
    fixture.run(|recorder| {
        // SAFETY: the session and queries are reset before any use, and the
        // refused calls record nothing.
        unsafe {
            recorder.reset_queries(&ours, 0, 2).unwrap();
            assert_refused(
                recorder.begin_query(&ours, 0, false),
                CommandError::Invalid(their_scope),
            );
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
            assert_refused(
                recorder.begin_query(&encodes, 0, false),
                CommandError::Invalid(their_scope),
            );
            assert_refused(
                recorder.begin_query(&occlusion, 0, false),
                CommandError::Invalid("only video queries begin in video coding scopes"),
            );
            recorder.begin_query(&ours, 0, false).unwrap();
            assert_refused(
                recorder.begin_query(&ours, 1, false),
                QueryError::StillActive(1),
            );
            assert_refused(recorder.end_video_coding(), QueryError::StillActive(1));
            recorder.end_query(&ours, 0).unwrap();
        }
        recorder.end_video_coding().unwrap();
    });
    drop((occlusion, ours, encodes, parameters, session, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn encodes_refuse_unfit_outputs_and_setups() {
    let Some(test) = encode_device("encodes_refuse_unfit_outputs_and_setups") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let good = frame.encode(&slices);
    let read_only = vk::BufferUsageFlags::VIDEO_ENCODE_SRC_KHR;
    let unwritable = video_buffer(&fixture, BITSTREAM_SIZE, read_only, encode_profile());
    let reference = idr_encode_reference();
    let VideoEncodeCodec::H264 {
        picture, slices, ..
    } = good.codec;
    let setup = Some(VideoSetup {
        slot_index: 0,
        picture: good.src,
        reference: &reference,
    });
    let cases = [
        (
            VideoEncode {
                dst: &unwritable,
                ..good
            },
            CommandError::MissingUsage("VIDEO_ENCODE_DST_KHR"),
        ),
        (
            VideoEncode {
                dst_offset: 1,
                ..good
            },
            CommandError::Invalid(BITSTREAMS),
        ),
        (
            VideoEncode {
                src: widened(good.src, 16),
                ..good
            },
            CommandError::Invalid(EXTENTS),
        ),
        (
            VideoEncode {
                codec: VideoEncodeCodec::H264 {
                    picture,
                    slices,
                    setup,
                },
                ..good
            },
            CommandError::Invalid(SETUP),
        ),
    ];
    fixture.run(|recorder| {
        in_encode_scope(recorder, &frame, |recorder| {
            for (encode, expected) in cases {
                // SAFETY: the encode is refused, so it records nothing.
                assert_refused(unsafe { recorder.encode_video(&encode) }, expected);
            }
        });
    });
    drop((unwritable, frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn encode_scopes_refuse_rates_and_levels_the_encoder_lacks() {
    let name = "encode_scopes_refuse_rates_and_levels_the_encoder_lacks";
    let Some(test) = encode_device(name) else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let layer = [VideoRateLayer {
        average_bitrate: 1,
        max_bitrate: 1,
        frame_rate: (30, 1),
    }];
    let layered = VideoRateControl {
        layers: &layer,
        ..disabled_rate_control().rate_control.unwrap()
    };
    let levels = frame.session.capabilities().encode.max_quality_levels;
    let past_levels = VideoCodingControl {
        quality_level: Some(levels),
        ..VideoCodingControl::default()
    };
    fixture.run(|recorder| {
        let (session, parameters) = (&frame.session, Some(&frame.parameters));
        // SAFETY: the scope is refused before it records.
        let begun =
            unsafe { recorder.begin_video_coding(session, parameters, &[], Some(&layered)) };
        assert_refused(
            begun,
            CommandError::Invalid("CBR and VBR take layers; other modes take none"),
        );
        in_encode_scope(recorder, &frame, |recorder| {
            // SAFETY: the control is refused before it records.
            let set = unsafe { recorder.control_video_coding(&past_levels) };
            assert_refused(
                set,
                CommandError::OverLimit {
                    what: "maxQualityLevels",
                    value: levels,
                    max: levels - 1,
                },
            );
        });
    });
    drop((frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn status_queries_need_a_family_that_reports_them() {
    let name = "status_queries_need_a_family_that_reports_them";
    let Some(test) = video_device(name) else {
        return;
    };
    let graphics = Fixture::new(&test);
    let family = graphics.timeline.queue().slot().family;
    if family_video(&test.device, family).result_status {
        skip(name, &"the graphics family reports result status");
        return;
    }
    let statuses = two_statuses(&test, true);
    graphics.run(|recorder| {
        // SAFETY: the query is refused before it records.
        let begun = unsafe { recorder.begin_query(&statuses, 0, false) };
        assert_refused(
            begun,
            CommandError::Invalid("the queue family reports result status"),
        );
    });
    drop((statuses, graphics));
    test.finish();
}
