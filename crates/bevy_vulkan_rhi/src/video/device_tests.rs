//! Device tests for the video core: capabilities and formats for H.264,
//! and a decode session's coding scope on the decode queue.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;
use vk::VideoSessionCreateFlagsKHR as SessionFlags;

use super::{
    video_capabilities, video_formats, VideoCapabilities, VideoCodec, VideoCodingControl,
    VideoEncodeLimits, VideoParameterSets, VideoPicture, VideoProfile, VideoRateControl,
    VideoReferenceSlot, VideoSession, VideoSessionDesc, VideoSessionParameters,
};
use crate::barrier::{Access, Contents};
use crate::commands::{CommandError, QueueTimeline};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::queue_selection::QueueRole;
use crate::test_fixture::Fixture;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

pub(super) const EXTENSIONS: [&core::ffi::CStr; 5] = [
    ash::khr::video_queue::NAME,
    ash::khr::video_decode_queue::NAME,
    ash::khr::video_decode_h264::NAME,
    ash::khr::video_encode_queue::NAME,
    ash::khr::video_encode_h264::NAME,
];

pub(super) const RESET: VideoCodingControl<'static> = VideoCodingControl {
    reset: true,
    rate_control: None,
    quality_level: None,
};

pub(super) fn video_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::VideoDecode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(EXTENSIONS);
    request
}

pub(super) fn video_device(test_name: &'static str) -> Option<TestDevice> {
    support_for(test_name, &EXTENSIONS, &[])?;
    test_device_with(test_name, &video_request())
}

pub(super) fn decode_profile() -> VideoProfile {
    VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: HIGH,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE,
    })
}

pub(super) fn decode_fixture(test: &TestDevice) -> Fixture {
    decode_fixture_on(&test.device)
}

pub(super) fn decode_fixture_on(device: &Arc<DeviceShared>) -> Fixture {
    Fixture {
        allocator: MemoryAllocator::new(device, AllocatorConfig::default()).unwrap(),
        timeline: QueueTimeline::new(device, QueueRole::VideoDecode).unwrap(),
    }
}

fn std_name(caps: &VideoCapabilities) -> &str {
    caps.std_header_version
        .extension_name_as_c_str()
        .unwrap()
        .to_str()
        .unwrap()
}

/// The first format the device takes for `usage` with the decode profile.
pub(super) fn decode_format(test: &TestDevice, usage: vk::ImageUsageFlags) -> vk::Format {
    let formats = video_formats(&test.device, &[decode_profile()], usage).unwrap();
    formats.first().expect("a format for the usage").format
}

/// A one-slot decode session at the smallest extent of at least 64 a side.
pub(super) fn session_desc(
    test: &TestDevice,
    caps: &VideoCapabilities,
) -> VideoSessionDesc<'static> {
    let side = |min: u32, granularity: u32| min.max(64).next_multiple_of(granularity);
    let extent = vk::Extent2D {
        width: side(
            caps.min_coded_extent.width,
            caps.picture_access_granularity.width,
        ),
        height: side(
            caps.min_coded_extent.height,
            caps.picture_access_granularity.height,
        ),
    };
    let dpb = decode_format(test, vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR);
    VideoSessionDesc {
        name: "decode",
        profile: decode_profile(),
        flags: vk::VideoSessionCreateFlagsKHR::empty(),
        picture_format: decode_format(test, vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR),
        max_coded_extent: extent,
        reference_picture_format: dpb,
        max_dpb_slots: 1,
        max_active_reference_pictures: 1,
    }
}

pub(super) fn empty_parameters(session: &Arc<VideoSession>) -> Arc<VideoSessionParameters> {
    let sets = VideoParameterSets::H264 {
        max_sps: 1,
        max_pps: 1,
        sps: &[],
        pps: &[],
    };
    // SAFETY: there are no sets, so no pointers.
    unsafe { VideoSessionParameters::new(session, "parameters", &sets, None) }.unwrap()
}

/// A DPB picture of the session's size, made for the decode profile.
pub(super) fn dpb_picture(
    fixture: &Fixture,
    desc: &VideoSessionDesc<'_>,
) -> (Arc<Image>, Arc<ImageView>) {
    let profiles = [desc.profile];
    let image_desc = ImageDesc {
        extent: vk::Extent3D {
            width: desc.max_coded_extent.width,
            height: desc.max_coded_extent.height,
            depth: 1,
        },
        video_profiles: &profiles,
        ..ImageDesc::new(
            "dpb",
            desc.reference_picture_format,
            vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR,
        )
    };
    let image = Image::new(&fixture.allocator, &image_desc).unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    (image, view)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn reports_h264_capabilities_and_formats() {
    let Some(test) = video_device("reports_h264_capabilities_and_formats") else {
        return;
    };
    let decode = video_capabilities(&test.device, &decode_profile()).unwrap();
    assert_eq!(std_name(&decode), "VK_STD_vulkan_video_codec_h264_decode");
    assert!(decode.min_coded_extent.width <= decode.max_coded_extent.width);
    assert!(decode.max_dpb_slots > 0);
    assert!(!decode.decode_flags.is_empty());
    let encode_profile = VideoProfile::new(VideoCodec::EncodeH264 { profile_idc: HIGH });
    let encode = video_capabilities(&test.device, &encode_profile).unwrap();
    assert_eq!(std_name(&encode), "VK_STD_vulkan_video_codec_h264_encode");
    assert!(encode.decode_flags.is_empty());
    assert_eq!(decode.encode, VideoEncodeLimits::default());
    assert!(encode.encode.max_bitrate > 0 && encode.encode.max_quality_levels > 0);
    let h264 = encode.encode.h264;
    assert!(
        h264.max_slice_count > 0 && h264.min_qp < h264.max_qp,
        "{h264:?}"
    );
    let disabled = vk::VideoEncodeRateControlModeFlagsKHR::DISABLED;
    assert!(encode.encode.rate_control_modes.contains(disabled));
    let written = vk::VideoEncodeFeedbackFlagsKHR::BITSTREAM_BYTES_WRITTEN;
    assert!(encode.encode.feedback_flags.contains(written));
    let sources = video_formats(
        &test.device,
        &[encode_profile],
        vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR,
    )
    .unwrap();
    assert!(!sources.is_empty());
    decode_format(&test, vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn begins_resets_and_ends_a_decode_scope() {
    let Some(test) = video_device("begins_resets_and_ends_a_decode_scope") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let (dpb, dpb_view) = dpb_picture(&fixture, &desc);
    let slots = [VideoReferenceSlot {
        slot_index: -1,
        picture: Some(VideoPicture {
            view: &dpb_view,
            coded_offset: vk::Offset2D::default(),
            coded_extent: desc.max_coded_extent,
            base_array_layer: 0,
        }),
    }];
    fixture.run(|recorder| {
        // SAFETY: the DPB picture is in its layout before the scope uses
        // it, the session is reset before anything else, and slot -1
        // needs no active slot.
        unsafe {
            recorder
                .image_barrier_on(
                    &dpb,
                    full_range(&dpb),
                    &[],
                    &[Access::VideoDecodeDpb],
                    Contents::Discard,
                )
                .unwrap();
            recorder
                .begin_video_coding(&session, Some(&parameters), &slots, None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
        }
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, dpb_view, dpb, fixture));
    test.finish();
}

pub(super) fn invalid<T>(result: Result<T, VulkanError>) -> bool {
    matches!(result, Err(VulkanError::Command(CommandError::Invalid(_))))
}

pub(super) fn not_active<T>(result: Result<T, VulkanError>) -> bool {
    matches!(
        result,
        Err(VulkanError::Command(CommandError::NotActive(_)))
    )
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_sessions_and_scopes_the_rules_forbid() {
    let Some(test) = video_device("refuses_sessions_and_scopes_the_rules_forbid") else {
        return;
    };
    let output = vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR;
    assert!(invalid(video_formats(&test.device, &[], output)));
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let desc = session_desc(&test, &caps);
    let fixture = decode_fixture(&test);
    let huge = VideoSessionDesc {
        max_coded_extent: vk::Extent2D {
            width: caps.max_coded_extent.width + 16,
            height: 64,
        },
        ..desc
    };
    let unlisted = VideoSessionDesc {
        reference_picture_format: vk::Format::R8_UNORM,
        ..desc
    };
    for bad in [huge, unlisted] {
        assert!(invalid(VideoSession::new(
            &fixture.allocator,
            &fixture.timeline,
            &bad
        )));
    }
    let graphics = Fixture::new(&test);
    let on_graphics = VideoSession::new(&fixture.allocator, &graphics.timeline, &desc);
    assert!(invalid(on_graphics));

    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = empty_parameters(&session);
    let past_end = [VideoReferenceSlot {
        slot_index: 1,
        picture: None,
    }];
    fixture.run(|recorder| {
        // SAFETY: each call is refused before it records.
        unsafe {
            assert!(invalid(recorder.begin_video_coding(
                &session,
                None,
                &[],
                None
            )));
            let slots = recorder.begin_video_coding(&session, Some(&parameters), &past_end, None);
            assert!(invalid(slots));
            let rate = VideoRateControl {
                mode: vk::VideoEncodeRateControlModeFlagsKHR::DISABLED,
                layers: &[],
                virtual_buffer_size_ms: 0,
                initial_virtual_buffer_size_ms: 0,
            };
            let decode_rate =
                recorder.begin_video_coding(&session, Some(&parameters), &[], Some(&rate));
            assert!(invalid(decode_rate));
            assert!(not_active(recorder.control_video_coding(&RESET)));
        }
        assert!(not_active(recorder.end_video_coding()));
    });
    graphics.run(|recorder| {
        // SAFETY: the call is refused before it records.
        let wrong_queue =
            unsafe { recorder.begin_video_coding(&session, Some(&parameters), &[], None) };
        assert!(invalid(wrong_queue));
    });
    drop((parameters, session, fixture, graphics));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn session_flags_need_their_features() {
    let Some(test) = video_device("session_flags_need_their_features") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let fixture = decode_fixture(&test);
    for (flags, needed) in [
        (SessionFlags::INLINE_QUERIES, "videoMaintenance1"),
        (SessionFlags::PROTECTED_CONTENT, "protectedMemory"),
    ] {
        let desc = VideoSessionDesc {
            flags,
            ..session_desc(&test, &caps)
        };
        let made = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc);
        assert!(
            matches!(
                made,
                Err(VulkanError::Command(CommandError::FeatureNotEnabled(feature)))
                    if feature == needed
            ),
            "{flags:?}: {made:?}"
        );
    }
    drop(fixture);
    test.finish();
}

/// A decode device whose sessions may take inline queries, or `None`
/// after a SKIP line without them.
pub(super) fn inline_query_device(name: &'static str) -> Option<TestDevice> {
    let mut extensions = EXTENSIONS.to_vec();
    extensions.push(ash::khr::video_maintenance1::NAME);
    support_for(name, &extensions, &["videoMaintenance1"])?;
    let mut request = video_request();
    request.extensions = extensions;
    request
        .features
        .enable(|f: vk::PhysicalDeviceVideoMaintenance1FeaturesKHR| f.video_maintenance1(true));
    test_device_with(name, &request)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn makes_an_inline_query_session_with_the_feature() {
    let name = "makes_an_inline_query_session_with_the_feature";
    let Some(test) = inline_query_device(name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let fixture = decode_fixture(&test);
    let desc = VideoSessionDesc {
        flags: SessionFlags::INLINE_QUERIES,
        ..session_desc(&test, &caps)
    };
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    drop((session, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn video_needs_the_extension() {
    let Some(test) = test_device("video_needs_the_extension") else {
        return;
    };
    let refused = video_capabilities(&test.device, &decode_profile());
    assert!(matches!(
        refused,
        Err(VulkanError::Command(CommandError::NeedsExtension(_)))
    ));
    test.finish();
}
