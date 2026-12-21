//! Device tests for H.264 decoding: the decodes and queries the rules
//! refuse.

use alloc::sync::Arc;

use ash::vk;

use super::capabilities::family_video;
use super::device_tests::{
    decode_fixture, decode_format, decode_profile, empty_parameters, invalid, not_active,
    session_desc, video_device, RESET,
};
use super::h264_test_sets::idr_decode_picture;
use super::{
    video_capabilities, VideoCapabilities, VideoDecode, VideoDecodeCodec, VideoPicture,
    VideoSession, VideoSessionDesc,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::test_fixture::Fixture;
use crate::test_support::{skip, TestDevice};

/// An intra-only decode session: no DPB slots.
fn intra_desc(desc: VideoSessionDesc<'static>) -> VideoSessionDesc<'static> {
    VideoSessionDesc {
        reference_picture_format: vk::Format::UNDEFINED,
        max_dpb_slots: 0,
        max_active_reference_pictures: 0,
        ..desc
    }
}

/// A bitstream buffer of `size` bytes for the decode profile.
pub(super) fn bitstream(fixture: &Fixture, size: u64) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "bitstream",
        size,
        usage: vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::for_video(&fixture.allocator, &desc, &[decode_profile()]).unwrap()
}

/// An output picture of `desc`'s size, readable by transfers.
pub(super) fn output(
    fixture: &Fixture,
    desc: &VideoSessionDesc<'_>,
) -> (Arc<Image>, Arc<ImageView>) {
    let profiles = [desc.profile];
    let usage = vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR | vk::ImageUsageFlags::TRANSFER_SRC;
    let image_desc = ImageDesc {
        extent: vk::Extent3D {
            width: desc.max_coded_extent.width,
            height: desc.max_coded_extent.height,
            depth: 1,
        },
        video_profiles: &profiles,
        ..ImageDesc::new("output", desc.picture_format, usage)
    };
    let image = Image::new(&fixture.allocator, &image_desc).unwrap();
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let view = ImageView::new(&image, &whole).unwrap();
    (image, view)
}

/// A pool of one result status query for the decode profile, or `None`
/// after a SKIP line when the decode family reports no result status.
pub(super) fn status_pool(
    test_name: &str,
    test: &TestDevice,
    fixture: &Fixture,
) -> Option<Arc<QueryPool>> {
    let family = fixture.timeline.queue().slot().family;
    if !family_video(&test.device, family).result_status {
        skip(test_name, &"the decode family reports no result status");
        return None;
    }
    let kind = QueryKind::ResultStatusOnly {
        profile: decode_profile(),
    };
    Some(QueryPool::new(&test.device, "status", kind, 1).unwrap())
}

/// A bitstream size both alignments allow.
fn aligned_size(caps: &VideoCapabilities) -> u64 {
    4096_u64.next_multiple_of(caps.min_bitstream_buffer_size_alignment.max(1))
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_decodes_and_queries_the_rules_forbid() {
    let Some(test) = video_device("refuses_decodes_and_queries_the_rules_forbid") else {
        return;
    };
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let one_slot = session_desc(&test, &caps);
    let usage = vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR | vk::ImageUsageFlags::TRANSFER_SRC;
    let intra = VideoSessionDesc {
        picture_format: decode_format(&test, usage),
        ..intra_desc(one_slot)
    };
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &intra).unwrap();
    let parameters = empty_parameters(&session);
    let dpb_session = VideoSession::new(&fixture.allocator, &fixture.timeline, &one_slot).unwrap();
    let dpb_parameters = empty_parameters(&dpb_session);
    let size = aligned_size(&caps);
    let src = bitstream(&fixture, size);
    let (_image, view) = output(&fixture, &intra);
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let status = status_pool(
        "refuses_decodes_and_queries_the_rules_forbid",
        &test,
        &fixture,
    );
    let picture = idr_decode_picture();
    let decode = VideoDecode {
        src: &src,
        src_offset: 0,
        src_range: size,
        dst: VideoPicture {
            view: &view,
            coded_offset: vk::Offset2D::default(),
            coded_extent: intra.max_coded_extent,
            base_array_layer: 0,
        },
        codec: VideoDecodeCodec::H264 {
            picture: &picture,
            slice_offsets: &[0],
        },
    };
    let no_slices = VideoDecode {
        codec: VideoDecodeCodec::H264 {
            picture: &picture,
            slice_offsets: &[],
        },
        ..decode
    };
    let slice_past_end = VideoDecode {
        codec: VideoDecodeCodec::H264 {
            picture: &picture,
            slice_offsets: &[u32::try_from(size).unwrap()],
        },
        ..decode
    };
    let misaligned = VideoDecode {
        src_offset: 1,
        src_range: size - caps.min_bitstream_buffer_size_alignment.max(1),
        ..decode
    };
    let mut too_big = decode;
    too_big.dst.coded_extent.width = caps.max_coded_extent.width + 16;
    fixture.run(|recorder| {
        // SAFETY: each refused call records nothing; each scope begun is
        // reset and ended.
        unsafe {
            assert!(not_active(recorder.decode_video(&decode)));
            if let Some(status) = &status {
                recorder.reset_queries(status, 0, 1).unwrap();
            }
            recorder
                .begin_video_coding(&session, Some(&parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
            for bad in [no_slices, slice_past_end, misaligned, too_big] {
                assert!(invalid(recorder.decode_video(&bad)), "{bad:?}");
            }
            assert!(invalid(recorder.begin_query(&occlusion, 0, false)));
            assert!(invalid(recorder.reset_queries(&occlusion, 0, 1)));
            if let Some(status) = &status {
                recorder.begin_query(status, 0, false).unwrap();
                assert!(recorder.end_video_coding().is_err(), "a query is active");
                recorder.end_query(status, 0).unwrap();
            }
            recorder.end_video_coding().unwrap();
            recorder
                .begin_video_coding(&dpb_session, Some(&dpb_parameters), &[], None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
            assert!(invalid(recorder.decode_video(&decode)));
            recorder.end_video_coding().unwrap();
        }
    });
    drop((
        parameters,
        session,
        dpb_parameters,
        dpb_session,
        view,
        src,
        fixture,
    ));
    test.finish();
}
