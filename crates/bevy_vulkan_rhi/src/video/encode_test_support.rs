//! Shared setup for the H.264 encode device tests: an encode device, an
//! intra-only session with its parameters, a synthetic source picture, a
//! bitstream buffer, and one encode recorded with a feedback query.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;
use ash::vk::native::{
    StdVideoEncodeH264PictureInfo, StdVideoEncodeH264ReferenceInfo, StdVideoEncodeH264SliceHeader,
};
use vk::VideoEncodeFeedbackFlagsKHR as Feedback;

use super::h264_test_sets::{idr_encode_reference, idr_picture, intra_slice, pps, sps};
use super::{
    video_formats, H264Slice, VideoCodec, VideoCodingControl, VideoEncode, VideoEncodeCodec,
    VideoParameterSets, VideoPicture, VideoProfile, VideoRateControl, VideoReferenceSlot,
    VideoSession, VideoSessionDesc, VideoSessionParameters, VideoSetup,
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
pub(super) const SIDE: u32 = 256;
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
    test_device_with(test_name, &encode_request())
}

/// A request for an encode queue and H.264 encoding.
pub(super) fn encode_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::VideoEncode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(EXTENSIONS);
    request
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

/// The first format the device takes for `usage` with the encode profile.
fn encode_format(test: &TestDevice, usage: vk::ImageUsageFlags) -> vk::Format {
    let formats = video_formats(&test.device, &[profile()], usage).unwrap();
    formats.first().expect("a format for the usage").format
}

/// A session for `SIDE` × `SIDE` pictures with `slots` DPB slots; none
/// makes it intra-only.
fn session_desc(test: &TestDevice, slots: u32) -> VideoSessionDesc<'static> {
    let reference_picture_format = if slots == 0 {
        vk::Format::UNDEFINED
    } else {
        encode_format(test, vk::ImageUsageFlags::VIDEO_ENCODE_DPB_KHR)
    };
    VideoSessionDesc {
        name: "encode",
        profile: profile(),
        flags: vk::VideoSessionCreateFlagsKHR::empty(),
        picture_format: encode_format(test, vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR),
        max_coded_extent: vk::Extent2D {
            width: SIDE,
            height: SIDE,
        },
        reference_picture_format,
        max_dpb_slots: slots,
        max_active_reference_pictures: slots,
    }
}

/// A `SIDE` × `SIDE` encode picture of `format` for `usage`, with a view
/// of the whole image.
fn picture_image(
    fixture: &Fixture,
    name: &'static str,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
) -> (Arc<Image>, Arc<ImageView>) {
    let profiles = [profile()];
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: SIDE,
            height: SIDE,
            depth: 1,
        },
        video_profiles: &profiles,
        ..ImageDesc::new(name, format, usage)
    };
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let view = ImageView::new(&image, &whole).unwrap();
    (image, view)
}

/// The whole of `view` as a `SIDE` × `SIDE` picture.
pub(super) fn whole_picture(view: &Arc<ImageView>) -> VideoPicture<'_> {
    VideoPicture {
        view,
        coded_offset: vk::Offset2D::default(),
        coded_extent: vk::Extent2D {
            width: SIDE,
            height: SIDE,
        },
        base_array_layer: 0,
    }
}

fn parameters(
    session: &Arc<VideoSession>,
    quality_level: Option<u32>,
) -> Arc<VideoSessionParameters> {
    let sets = VideoParameterSets::H264 {
        max_sps: 1,
        max_pps: 1,
        sps: &[sps(SIDE, SIDE)],
        pps: &[pps()],
    };
    // SAFETY: the sets' pointers are null, and no flag calls for them.
    unsafe { VideoSessionParameters::new(session, "parameters", &sets, quality_level) }.unwrap()
}

/// The source picture: a luma ramp with flat chroma, in a 4:2:0 image.
fn source(fixture: &Fixture, format: vk::Format) -> (Arc<Image>, Arc<ImageView>, Arc<Buffer>) {
    let usage = vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR | vk::ImageUsageFlags::TRANSFER_DST;
    let (image, view) = picture_image(fixture, "source", format, usage);
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let staging = fixture.buffer(&source_texels(), usage, MemoryUsage::Upload);
    (image, view, staging)
}

/// The source picture's NV12 texels: a horizontal luma ramp, then flat
/// interleaved chroma at half resolution.
pub(super) fn source_texels() -> Vec<u8> {
    let luma = (0..SIDE * SIDE).map(|texel| (texel % SIDE) as u8);
    let chroma = core::iter::repeat_n(128, (SIDE * SIDE / 2) as usize);
    luma.chain(chroma).collect()
}

pub(super) fn plane_copy(
    aspect: vk::ImageAspectFlags,
    offset: u64,
    side: u32,
) -> vk::BufferImageCopy {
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

pub(super) fn bitstream(fixture: &Fixture) -> Arc<Buffer> {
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
/// source, the host-readable buffer it is encoded into and, for a session
/// with a DPB slot, the picture it is kept in as a reference picture.
pub(super) struct Frame {
    pub(super) session: Arc<VideoSession>,
    pub(super) parameters: Arc<VideoSessionParameters>,
    pub(super) output: Arc<Buffer>,
    image: Arc<Image>,
    view: Arc<ImageView>,
    staging: Arc<Buffer>,
    dpb: Option<(Arc<Image>, Arc<ImageView>)>,
    quality_level: Option<u32>,
    picture: StdVideoEncodeH264PictureInfo,
    reference: StdVideoEncodeH264ReferenceInfo,
    header: StdVideoEncodeH264SliceHeader,
}

impl Frame {
    /// An intra-only frame: no DPB slot, and nothing refers to it.
    pub(super) fn new(test: &TestDevice, fixture: &Fixture) -> Self {
        Self::with_slots(test, fixture, 0, None)
    }

    /// A frame kept as a reference picture in DPB slot 0, as H.264
    /// keeps every IDR picture, encoded at `quality_level`.
    pub(super) fn with_reference(
        test: &TestDevice,
        fixture: &Fixture,
        quality_level: Option<u32>,
    ) -> Self {
        Self::with_slots(test, fixture, 1, quality_level)
    }

    fn with_slots(
        test: &TestDevice,
        fixture: &Fixture,
        slots: u32,
        quality_level: Option<u32>,
    ) -> Self {
        let desc = session_desc(test, slots);
        let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
        let parameters = parameters(&session, quality_level);
        let (image, view, staging) = source(fixture, desc.picture_format);
        let usage = vk::ImageUsageFlags::VIDEO_ENCODE_DPB_KHR;
        let dpb = (slots > 0)
            .then(|| picture_image(fixture, "dpb", desc.reference_picture_format, usage));
        Self {
            session,
            parameters,
            output: bitstream(fixture),
            image,
            view,
            staging,
            quality_level,
            picture: idr_picture(dpb.is_some()),
            dpb,
            reference: idr_encode_reference(),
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
            src: whole_picture(&self.view),
            codec: VideoEncodeCodec::H264 {
                picture: &self.picture,
                slices,
                setup: self.dpb.as_ref().map(|(_, dpb)| VideoSetup {
                    slot_index: 0,
                    picture: whole_picture(dpb),
                    reference: &self.reference,
                }),
            },
        }
    }

    /// The DPB pictures the scope binds: the setup picture, not yet
    /// active, for a frame kept as a reference picture.
    fn bound_slots(&self) -> Vec<VideoReferenceSlot<'_>> {
        self.dpb
            .iter()
            .map(|(_, dpb)| VideoReferenceSlot {
                slot_index: -1,
                picture: Some(whole_picture(dpb)),
            })
            .collect()
    }

    /// Readies the DPB picture, if any, for the encode to write.
    fn ready_dpb(&self, recorder: &mut CommandRecorder<'_>) {
        if let Some((dpb, _)) = &self.dpb {
            // SAFETY: nothing used the DPB picture before; the barrier
            // orders the encode's write after nothing.
            unsafe {
                recorder
                    .image_barrier_on(
                        dpb,
                        full_range(dpb),
                        &[],
                        &[Access::VideoEncodeDpb],
                        Contents::Discard,
                    )
                    .unwrap();
            }
        }
    }

    /// Uploads the source, ready to encode.
    pub(super) fn ready_source(&self, recorder: &mut CommandRecorder<'_>) {
        upload(recorder, &self.image, &self.staging);
    }

    /// Uploads the source and encodes it with rate control disabled,
    /// measured by `feedback`'s query 0, if any.
    pub(super) fn record(
        &self,
        recorder: &mut CommandRecorder<'_>,
        feedback: Option<&Arc<QueryPool>>,
    ) {
        let slices = self.slices();
        let encode = self.encode(&slices);
        let slots = self.bound_slots();
        let control = VideoCodingControl {
            quality_level: self.quality_level,
            ..disabled_rate_control()
        };
        self.ready_source(recorder);
        self.ready_dpb(recorder);
        // SAFETY: the session is reset first, the source and any DPB
        // picture are ready, and the query is reset before it begins.
        unsafe {
            if let Some(feedback) = feedback {
                recorder.reset_queries(feedback, 0, 1).unwrap();
            }
            recorder
                .begin_video_coding(&self.session, Some(&self.parameters), &slots, None)
                .unwrap();
            recorder.control_video_coding(&control).unwrap();
            if let Some(feedback) = feedback {
                recorder.begin_query(feedback, 0, false).unwrap();
            }
            recorder.encode_video(&encode).unwrap();
            if let Some(feedback) = feedback {
                recorder.end_query(feedback, 0).unwrap();
            }
        }
        recorder.end_video_coding().unwrap();
    }

    /// Runs [`Self::record`] with `feedback`, readies the output for the
    /// host and waits.
    pub(super) fn encode_with_feedback(&self, fixture: &Fixture, feedback: &Arc<QueryPool>) {
        fixture.run(|recorder| {
            self.record(recorder, Some(feedback));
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
