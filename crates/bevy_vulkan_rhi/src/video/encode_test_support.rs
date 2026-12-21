//! Shared setup for the H.264 encode device tests: an encode device, an
//! intra-only session with its parameters, a synthetic source picture, a
//! bitstream buffer, and one encode recorded with a feedback query.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;
use ash::vk::native::{StdVideoEncodeH264PictureInfo, StdVideoEncodeH264SliceHeader};
use vk::VideoEncodeFeedbackFlagsKHR as Feedback;

use super::h264_test_sets::{idr_picture, intra_slice, pps, sps};
use super::{
    video_formats, H264Slice, VideoCodec, VideoCodingControl, VideoEncode, VideoEncodeCodec,
    VideoParameterSets, VideoPicture, VideoProfile, VideoRateControl, VideoSession,
    VideoSessionDesc, VideoSessionParameters,
};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_fixture::Fixture;
use crate::test_support::{support_for, test_device_with, TestDevice};

const EXTENSIONS: [&core::ffi::CStr; 3] = [
    ash::khr::video_queue::NAME,
    ash::khr::video_encode_queue::NAME,
    ash::khr::video_encode_h264::NAME,
];
const SIDE: u32 = 256;
pub(super) const BITSTREAM_SIZE: u64 = 1 << 20;
const QP: i32 = 26;
/// What the feedback queries report: the encode's offset and size in the
/// bitstream buffer, then its status.
const FEEDBACK: Feedback = Feedback::from_raw(
    Feedback::BITSTREAM_BUFFER_OFFSET.as_raw() | Feedback::BITSTREAM_BYTES_WRITTEN.as_raw(),
);

/// A device with an encode queue and H.264 encoding, or `None` after a
/// SKIP line when there is none.
pub(super) fn encode_device(test_name: &'static str) -> Option<TestDevice> {
    support_for(test_name, &EXTENSIONS, &[])?;
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::VideoEncode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(EXTENSIONS);
    test_device_with(test_name, &request)
}

pub(super) fn profile() -> VideoProfile {
    VideoProfile::new(VideoCodec::EncodeH264 { profile_idc: HIGH })
}

pub(super) fn encode_fixture(test: &TestDevice) -> Fixture {
    Fixture {
        allocator: MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap(),
        timeline: QueueTimeline::new(&test.device, QueueRole::VideoEncode).unwrap(),
    }
}

/// A pool of one feedback query for [`profile`].
pub(super) fn feedback_pool(test: &TestDevice) -> Arc<QueryPool> {
    let kind = QueryKind::VideoEncodeFeedback {
        profile: profile(),
        flags: FEEDBACK,
    };
    QueryPool::new(&test.device, "feedback", kind, 1).unwrap()
}

/// The NAL unit types after each start code in `bytes`.
pub(super) fn nal_types(bytes: &[u8]) -> Vec<u8> {
    bytes
        .windows(4)
        .filter(|window| window[..3] == [0, 0, 1])
        .map(|window| window[3] & 0x1f)
        .collect()
}

pub(super) fn disabled_rate_control() -> VideoCodingControl<'static> {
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

/// One IDR picture to encode: the session and parameters coding it, its
/// source, and the host-readable buffer it is encoded into.
pub(super) struct Frame {
    pub(super) session: Arc<VideoSession>,
    pub(super) parameters: Arc<VideoSessionParameters>,
    pub(super) output: Arc<Buffer>,
    coded_extent: vk::Extent2D,
    image: Arc<Image>,
    view: Arc<ImageView>,
    staging: Arc<Buffer>,
    picture: StdVideoEncodeH264PictureInfo,
    header: StdVideoEncodeH264SliceHeader,
}

impl Frame {
    pub(super) fn new(test: &TestDevice, fixture: &Fixture) -> Self {
        let desc = session_desc(test);
        let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
        let parameters = parameters(&session);
        let (image, view, staging) = source(fixture, desc.picture_format);
        Self {
            session,
            parameters,
            output: bitstream(fixture),
            coded_extent: desc.max_coded_extent,
            image,
            view,
            staging,
            picture: idr_picture(),
            header: intra_slice(),
        }
    }

    /// The picture's one slice, which covers it.
    pub(super) fn slices(&self) -> [H264Slice<'_>; 1] {
        [H264Slice {
            header: &self.header,
            constant_qp: QP,
        }]
    }

    /// The whole picture encoded as `slices` into the whole output.
    pub(super) fn encode<'a>(&'a self, slices: &'a [H264Slice<'a>]) -> VideoEncode<'a> {
        VideoEncode {
            dst: &self.output,
            dst_offset: 0,
            dst_range: BITSTREAM_SIZE,
            src: VideoPicture {
                view: &self.view,
                coded_offset: vk::Offset2D::default(),
                coded_extent: self.coded_extent,
                base_array_layer: 0,
            },
            codec: VideoEncodeCodec::H264 {
                picture: &self.picture,
                slices,
            },
        }
    }

    /// Uploads the source and encodes it with rate control disabled,
    /// measured by `feedback`'s query 0, then readies the output for the
    /// host and waits.
    pub(super) fn encode_with_feedback(&self, fixture: &Fixture, feedback: &Arc<QueryPool>) {
        let slices = self.slices();
        let encode = self.encode(&slices);
        fixture.run(|recorder| {
            upload(recorder, &self.image, &self.staging);
            // SAFETY: the session is reset first, the source is ready, and
            // the query is reset before it begins.
            unsafe {
                recorder.reset_queries(feedback, 0, 1).unwrap();
                recorder
                    .begin_video_coding(&self.session, Some(&self.parameters), &[], None)
                    .unwrap();
                recorder
                    .control_video_coding(&disabled_rate_control())
                    .unwrap();
                recorder.begin_query(feedback, 0, false).unwrap();
                recorder.encode_video(&encode).unwrap();
                recorder.end_query(feedback, 0).unwrap();
            }
            recorder.end_video_coding().unwrap();
            recorder
                .buffer_barrier(
                    &self.output,
                    &[Access::VideoEncodeBitstream],
                    &[Access::HostRead],
                )
                .unwrap();
        });
    }
}
