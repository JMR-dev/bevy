//! Device tests for the sessions, parameters and profiles that are refused
//! before the driver sees them, each with the exact error.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;
use ash::vk::native::StdVideoH265ProfileIdc_STD_VIDEO_H265_PROFILE_IDC_MAIN as H265_MAIN;

use super::device_tests::{
    decode_fixture, decode_profile, empty_parameters, session_desc, video_device, EXTENSIONS,
};
use super::h264_test_sets::{pps, sps};
use super::{
    video_capabilities, video_formats, VideoCapabilities, VideoCodec, VideoParameterSets,
    VideoProfile, VideoSession, VideoSessionDesc, VideoSessionParameters,
};
use crate::commands::CommandError;
use crate::device_request::DeviceRequest;
use crate::queue_selection::QueueRole;
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{support_for, test_device_with, TestDevice};

const DST: vk::ImageUsageFlags = vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR;

/// A device with a decode queue and `extensions`, or `None` after a SKIP
/// line without them.
fn device_with(name: &'static str, extensions: &[&'static CStr]) -> Option<TestDevice> {
    support_for(name, extensions, &[])?;
    let mut request = DeviceRequest {
        queue_roles: vec![QueueRole::VideoDecode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(extensions);
    test_device_with(name, &request)
}

/// Sessions `desc` and the profile's `caps` rule out, and why.
fn unfit_sessions<'a>(
    desc: VideoSessionDesc<'a>,
    caps: &VideoCapabilities,
) -> Vec<(VideoSessionDesc<'a>, CommandError)> {
    let mut huge = desc;
    huge.max_coded_extent.width = caps.max_coded_extent.width + 16;
    let slots = VideoSessionDesc {
        max_dpb_slots: caps.max_dpb_slots + 1,
        ..desc
    };
    let output = VideoSessionDesc {
        picture_format: vk::Format::R8_UNORM,
        ..desc
    };
    let reference = VideoSessionDesc {
        reference_picture_format: vk::Format::R8_UNORM,
        ..desc
    };
    let extent = "the coded extent is within the profile's range";
    let format = "session formats are ones the profile takes for their use";
    vec![
        (huge, CommandError::Invalid(extent)),
        (
            slots,
            CommandError::OverLimit {
                what: "maxDpbSlots",
                value: caps.max_dpb_slots + 1,
                max: caps.max_dpb_slots,
            },
        ),
        (output, CommandError::Invalid(format)),
        (reference, CommandError::Invalid(format)),
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sessions_refuse_what_their_profile_or_queue_cant_code() {
    let name = "sessions_refuse_what_their_profile_or_queue_cant_code";
    let Some(test) = video_device(name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    for (unfit, expected) in unfit_sessions(desc, &caps) {
        let made = VideoSession::new(&fixture.allocator, &fixture.timeline, &unfit);
        assert_refused(made, expected);
    }
    let graphics = Fixture::new(&test);
    assert_refused(
        VideoSession::new(&fixture.allocator, &graphics.timeline, &desc),
        CommandError::Invalid("sessions are made for a queue family that codes their profile"),
    );
    let other = Fixture::on(&test.another_device());
    assert_refused(
        VideoSession::new(&fixture.allocator, &other.timeline, &desc),
        CommandError::Invalid("the allocator and timeline are for different devices"),
    );
    drop((other, graphics, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decode_parameters_refuse_too_many_sets_and_encode_uses() {
    let name = "decode_parameters_refuse_too_many_sets_and_encode_uses";
    let Some(test) = video_device(name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let (sps, pps) = ([sps(64, 64)], [pps()]);
    let sets = |max_sps, max_pps| VideoParameterSets::H264 {
        max_sps,
        max_pps,
        sps: &sps,
        pps: &pps,
    };
    let over = |what| CommandError::OverLimit {
        what,
        value: 1,
        max: 0,
    };
    let cases = [
        (sets(0, 1), None, over("maxStdSPSCount")),
        (sets(1, 0), None, over("maxStdPPSCount")),
        (
            sets(1, 1),
            Some(0),
            CommandError::Invalid("only encode session parameters have a quality level"),
        ),
    ];
    for (sets, level, expected) in cases {
        // SAFETY: the sets' pointers are null, and no flag calls for them.
        let made = unsafe { VideoSessionParameters::new(&session, "refused", &sets, level) };
        assert_refused(made, expected);
    }
    let parameters = empty_parameters(&session);
    assert_refused(
        parameters.encoded_h264(Some(0), None),
        CommandError::Invalid("H.264 sets come from H.264 encode parameters"),
    );
    drop((parameters, session, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn h264_sets_dont_make_h265_parameters() {
    let name = "h264_sets_dont_make_h265_parameters";
    let extensions = [
        ash::khr::video_queue::NAME,
        ash::khr::video_decode_queue::NAME,
        ash::khr::video_decode_h264::NAME,
        ash::khr::video_decode_h265::NAME,
    ];
    let Some(test) = device_with(name, &extensions) else {
        return;
    };
    let profile = VideoProfile::new(VideoCodec::DecodeH265 {
        profile_idc: H265_MAIN,
    });
    let caps = video_capabilities(&test.device, &profile).unwrap();
    let formats = video_formats(&test.device, &[profile], DST).unwrap();
    let desc = VideoSessionDesc {
        name: "h265",
        profile,
        flags: vk::VideoSessionCreateFlagsKHR::empty(),
        picture_format: formats.first().expect("an output format").format,
        max_coded_extent: caps.min_coded_extent,
        reference_picture_format: vk::Format::UNDEFINED,
        max_dpb_slots: 0,
        max_active_reference_pictures: 0,
    };
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let sets = VideoParameterSets::H264 {
        max_sps: 1,
        max_pps: 1,
        sps: &[],
        pps: &[],
    };
    // SAFETY: there are no sets, so no pointers.
    let made = unsafe { VideoSessionParameters::new(&session, "h264", &sets, None) };
    assert_refused(
        made,
        CommandError::Invalid("parameter sets match the session's codec"),
    );
    drop((session, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn each_codec_needs_its_own_extension() {
    // The queues alone, without any codec.
    let [video, decode, _, encode, _] = EXTENSIONS;
    let queues = [video, decode, encode];
    let Some(test) = device_with("each_codec_needs_its_own_extension", &queues) else {
        return;
    };
    let h265 = VideoCodec::DecodeH265 {
        profile_idc: H265_MAIN,
    };
    for (codec, extension) in [
        (decode_profile().codec, "VK_KHR_video_decode_h264"),
        (h265, "VK_KHR_video_decode_h265"),
        (
            VideoCodec::EncodeH264 { profile_idc: HIGH },
            "VK_KHR_video_encode_h264",
        ),
        (
            VideoCodec::EncodeH265 {
                profile_idc: H265_MAIN,
            },
            "VK_KHR_video_encode_h265",
        ),
    ] {
        let profile = VideoProfile::new(codec);
        let needed = || CommandError::NeedsExtension(extension);
        assert_refused(video_capabilities(&test.device, &profile), needed());
        assert_refused(video_formats(&test.device, &[profile], DST), needed());
    }
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn queries_about_profiles_need_well_formed_ones() {
    let Some(test) = video_device("queries_about_profiles_need_well_formed_ones") else {
        return;
    };
    let two_depths = VideoProfile {
        luma_bit_depth: vk::VideoComponentBitDepthFlagsKHR::TYPE_8
            | vk::VideoComponentBitDepthFlagsKHR::TYPE_10,
        ..decode_profile()
    };
    assert_refused(
        video_capabilities(&test.device, &two_depths),
        CommandError::Invalid("profiles name one chroma subsampling and one depth per component"),
    );
    let undefined_layout = VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: HIGH,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::from_raw(1 << 2),
    });
    let expected = || CommandError::Invalid("H.264 profiles name one picture layout known here");
    assert_refused(
        video_capabilities(&test.device, &undefined_layout),
        expected(),
    );
    assert_refused(
        video_formats(&test.device, &[undefined_layout], DST),
        expected(),
    );
    assert_refused(
        video_formats(&test.device, &[], DST),
        CommandError::Invalid("formats are asked for at least one profile"),
    );
    test.finish();
}
