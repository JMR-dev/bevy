//! Device tests for H.264 encoding: a synthetic frame encoded as one IDR
//! picture with rate control disabled, its size read from a feedback
//! query, and the SPS and PPS read from the session parameters.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;
use vk::VideoEncodeFeedbackFlagsKHR as Feedback;

use super::h264_test_sets::{idr_picture, intra_slice, pps, sps};
use super::{
    video_capabilities, video_formats, H264Slice, VideoCapabilities, VideoCodec,
    VideoCodingControl, VideoEncode, VideoEncodeCodec, VideoParameterSets, VideoPicture,
    VideoProfile, VideoRateControl, VideoSession, VideoSessionDesc, VideoSessionParameters,
};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_fixture::{read, Fixture};
use crate::test_support::{support_for, test_device_with, TestDevice};

const EXTENSIONS: [&core::ffi::CStr; 3] = [
    ash::khr::video_queue::NAME,
    ash::khr::video_encode_queue::NAME,
    ash::khr::video_encode_h264::NAME,
];
const SIDE: u32 = 256;
const BITSTREAM_SIZE: u64 = 1 << 20;
const QP: i32 = 26;
const FEEDBACK: Feedback = Feedback::from_raw(
    Feedback::BITSTREAM_BUFFER_OFFSET.as_raw() | Feedback::BITSTREAM_BYTES_WRITTEN.as_raw(),
);

fn encode_device(test_name: &'static str) -> Option<TestDevice> {
    support_for(test_name, &EXTENSIONS, &[])?;
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::VideoEncode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(EXTENSIONS);
    test_device_with(test_name, &request)
}

fn profile() -> VideoProfile {
    VideoProfile::new(VideoCodec::EncodeH264 { profile_idc: HIGH })
}

fn encode_fixture(test: &TestDevice) -> Fixture {
    Fixture {
        allocator: MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap(),
        timeline: QueueTimeline::new(&test.device, QueueRole::VideoEncode).unwrap(),
    }
}

/// An intra-only session for `SIDE` × `SIDE` pictures.
fn session_desc(test: &TestDevice) -> VideoSessionDesc<'static> {
    let usage = vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR;
    let formats = video_formats(&test.device, &[profile()], usage).unwrap();
    VideoSessionDesc {
        name: "encode",
        profile: profile(),
        flags: vk::VideoSessionCreateFlagsKHR::empty(),
        picture_format: formats[0].format,
        max_coded_extent: vk::Extent2D {
            width: SIDE,
            height: SIDE,
        },
        reference_picture_format: vk::Format::UNDEFINED,
        max_dpb_slots: 0,
        max_active_reference_pictures: 0,
    }
}

fn parameters(session: &Arc<VideoSession>) -> Arc<VideoSessionParameters> {
    let sets = VideoParameterSets::H264 {
        max_sps: 1,
        max_pps: 1,
        sps: &[sps(SIDE, SIDE)],
        pps: &[pps()],
    };
    VideoSessionParameters::new(session, "parameters", &sets).unwrap()
}

/// The source picture: a luma ramp with flat chroma, in a 4:2:0 image.
fn source(fixture: &Fixture, format: vk::Format) -> (Arc<Image>, Arc<ImageView>, Arc<Buffer>) {
    let profiles = [profile()];
    let usage = vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIDE,
            height: SIDE,
            depth: 1,
        },
        video_profiles: &profiles,
        ..ImageDesc::new("source", format, usage)
    };
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let view = ImageView::new(
        &image,
        &ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D),
    )
    .unwrap();
    let luma = (0..SIDE * SIDE).map(|texel| (texel % SIDE) as u8);
    let chroma = core::iter::repeat_n(128, (SIDE * SIDE / 2) as usize);
    let texels: Vec<u8> = luma.chain(chroma).collect();
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let staging = fixture.buffer(&texels, usage, MemoryUsage::Upload);
    (image, view, staging)
}

fn plane_copy(aspect: vk::ImageAspectFlags, offset: u64, side: u32) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        buffer_offset: offset,
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: aspect,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        },
        image_extent: vk::Extent3D {
            width: side,
            height: side,
            depth: 1,
        },
        ..Default::default()
    }
}

/// Copies the staged texels into both planes and readies the picture.
fn upload(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>, staging: &Arc<Buffer>) {
    let range = full_range(image);
    let regions = [
        plane_copy(vk::ImageAspectFlags::PLANE_0, 0, SIDE),
        plane_copy(
            vk::ImageAspectFlags::PLANE_1,
            u64::from(SIDE * SIDE),
            SIDE / 2,
        ),
    ];
    let layout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    // SAFETY: the barriers order the copy after nothing and before the
    // encode's read.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                range,
                &[],
                &[Access::TransferWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder
            .copy_buffer_to_image(staging, image, layout, &regions)
            .unwrap();
        recorder
            .image_barrier_on(
                image,
                range,
                &[Access::TransferWrite],
                &[Access::VideoEncodeSrc],
                Contents::Keep,
            )
            .unwrap();
    }
}

fn bitstream(fixture: &Fixture) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "bitstream",
        size: BITSTREAM_SIZE,
        usage: vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::for_video(&fixture.allocator, &desc, &[profile()]).unwrap()
}

/// The NAL unit types after each start code in `bytes`.
fn nal_types(bytes: &[u8]) -> Vec<u8> {
    bytes
        .windows(4)
        .filter(|window| window[..3] == [0, 0, 1])
        .map(|window| window[3] & 0x1f)
        .collect()
}

fn disabled_rate_control() -> VideoCodingControl<'static> {
    VideoCodingControl {
        reset: true,
        rate_control: Some(VideoRateControl {
            mode: vk::VideoEncodeRateControlModeFlagsKHR::DISABLED,
            layers: &[],
            virtual_buffer_size_ms: 0,
            initial_virtual_buffer_size_ms: 0,
        }),
        quality_level: None,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn encodes_a_frame_as_an_h264_idr_picture() {
    let Some(test) = encode_device("encodes_a_frame_as_an_h264_idr_picture") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let desc = session_desc(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = parameters(&session);
    let headers = parameters.encoded_h264(Some(0), Some(0)).unwrap();
    assert_eq!(nal_types(&headers), [7, 8], "{headers:02x?}");

    let (image, view, staging) = source(&fixture, desc.picture_format);
    let output = bitstream(&fixture);
    let kind = QueryKind::VideoEncodeFeedback {
        profile: profile(),
        flags: FEEDBACK,
    };
    let feedback = QueryPool::new(&test.device, "feedback", kind, 1).unwrap();
    let picture = idr_picture();
    let header = intra_slice();
    let slices = [H264Slice {
        header: &header,
        constant_qp: QP,
    }];
    let encode = VideoEncode {
        dst: &output,
        dst_offset: 0,
        dst_range: BITSTREAM_SIZE,
        src: VideoPicture {
            view: &view,
            coded_offset: vk::Offset2D::default(),
            coded_extent: desc.max_coded_extent,
            base_array_layer: 0,
        },
        codec: VideoEncodeCodec::H264 {
            picture: &picture,
            slices: &slices,
        },
    };
    fixture.run(|recorder| {
        upload(recorder, &image, &staging);
        // SAFETY: the session is reset first, the source is ready, and the
        // query is reset before it begins.
        unsafe {
            recorder.reset_queries(&feedback, 0, 1).unwrap();
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            recorder.begin_query(&feedback, 0, false).unwrap();
            recorder.encode_video(&encode).unwrap();
            recorder.end_query(&feedback, 0).unwrap();
        }
        recorder.end_video_coding().unwrap();
        recorder
            .buffer_barrier(
                &output,
                &[Access::VideoEncodeBitstream],
                &[Access::HostRead],
            )
            .unwrap();
    });

    let results = feedback.results(0, 1).unwrap();
    let [offset, written, status] = results[0].as_deref().unwrap() else {
        panic!("three values: {results:?}");
    };
    assert_eq!(*status, 1, "VK_QUERY_RESULT_STATUS_COMPLETE_KHR");
    let bytes = read(&output);
    let start = usize::try_from(*offset).unwrap();
    let end = start + usize::try_from(*written).unwrap();
    let encoded = &bytes[start..end];
    assert!(encoded.len() > 16, "{written} bytes");
    assert!(nal_types(encoded).contains(&5), "{:02x?}", &encoded[..16]);
    drop((
        parameters, session, view, image, staging, output, feedback, fixture,
    ));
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
    let desc = session_desc(&test);
    let caps: VideoCapabilities = video_capabilities(&test.device, &profile()).unwrap();
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
    let parameters = parameters(&session);
    let (_image, view, _staging) = source(&fixture, desc.picture_format);
    let output = bitstream(&fixture);
    let picture = idr_picture();
    let header = intra_slice();
    let slices = [H264Slice {
        header: &header,
        constant_qp: QP,
    }];
    let encode = VideoEncode {
        dst: &output,
        dst_offset: 0,
        dst_range: BITSTREAM_SIZE,
        src: VideoPicture {
            view: &view,
            coded_offset: vk::Offset2D::default(),
            coded_extent: desc.max_coded_extent,
            base_array_layer: 0,
        },
        codec: VideoEncodeCodec::H264 {
            picture: &picture,
            slices: &slices,
        },
    };
    let misaligned = VideoEncode {
        dst_offset: 1,
        dst_range: BITSTREAM_SIZE - caps.min_bitstream_buffer_size_alignment,
        ..encode
    };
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
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
            assert!(invalid(recorder.encode_video(&misaligned)));
            assert!(matches!(
                recorder.control_video_coding(&too_good),
                Err(VulkanError::Command(CommandError::OverLimit { .. }))
            ));
        }
        recorder.end_video_coding().unwrap();
    });
    drop((parameters, session, view, output, fixture));
    test.finish();
}
