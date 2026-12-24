//! Device tests for H.264 decoding: the decodes and queries the rules
//! refuse.

use alloc::sync::Arc;

use ash::vk;

use super::capabilities::family_video;
use super::device_tests::{
    decode_fixture, decode_format, decode_profile, empty_parameters, invalid, not_active,
    session_desc, video_device, RESET,
};
use super::h264_test_sets::{idr_decode_picture, idr_decode_reference};
use super::{
    video_capabilities, VideoCapabilities, VideoDecode, VideoDecodeCodec, VideoPicture,
    VideoSession, VideoSessionDesc, VideoSetup,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandError, CommandPool, QueueTimeline};
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryError, QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::test_fixture::Fixture;
use crate::test_support::{skip, TestDevice};

/// An intra-only decode session: no DPB slots.
pub(super) fn intra_desc(desc: VideoSessionDesc<'static>) -> VideoSessionDesc<'static> {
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

/// The usage of an output picture that transfers can read.
pub(super) const OUTPUT_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR.as_raw() | vk::ImageUsageFlags::TRANSFER_SRC.as_raw(),
);

/// An output picture of `desc`'s size and picture format, for `usage`.
pub(super) fn output(
    fixture: &Fixture,
    desc: &VideoSessionDesc<'_>,
    usage: vk::ImageUsageFlags,
) -> (Arc<Image>, Arc<ImageView>) {
    let profiles = [desc.profile];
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
pub(super) fn aligned_size(caps: &VideoCapabilities) -> u64 {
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
    let intra = VideoSessionDesc {
        picture_format: decode_format(&test, OUTPUT_USAGE),
        ..intra_desc(one_slot)
    };
    let fixture = decode_fixture(&test);
    let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &intra).unwrap();
    let parameters = empty_parameters(&session);
    let dpb_session = VideoSession::new(&fixture.allocator, &fixture.timeline, &one_slot).unwrap();
    let dpb_parameters = empty_parameters(&dpb_session);
    let size = aligned_size(&caps);
    let src = bitstream(&fixture, size);
    let (_image, view) = output(&fixture, &intra, OUTPUT_USAGE);
    let occlusion = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let transfer_dst = vk::BufferUsageFlags::TRANSFER_DST;
    let results = fixture.buffer(&[0; 16], transfer_dst, MemoryUsage::Readback);
    let status = status_pool(
        "refuses_decodes_and_queries_the_rules_forbid",
        &test,
        &fixture,
    );
    let picture = idr_decode_picture(false);
    let reference = idr_decode_reference();
    let output = VideoPicture {
        view: &view,
        coded_offset: vk::Offset2D::default(),
        coded_extent: intra.max_coded_extent,
        base_array_layer: 0,
    };
    let codec = |slice_offsets, setup| VideoDecodeCodec::H264 {
        picture: &picture,
        slice_offsets,
        setup,
    };
    let decode = VideoDecode {
        src: &src,
        src_offset: 0,
        src_range: size,
        dst: output,
        codec: codec(&[0], None),
    };
    let no_slices = VideoDecode {
        codec: codec(&[], None),
        ..decode
    };
    let past_end = [u32::try_from(size).unwrap()];
    let slice_past_end = VideoDecode {
        codec: codec(&past_end, None),
        ..decode
    };
    let setup = VideoSetup {
        slot_index: 0,
        picture: output,
        reference: &reference,
    };
    let setup_without_slots = VideoDecode {
        codec: codec(&[0], Some(setup)),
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
            for bad in [
                no_slices,
                slice_past_end,
                misaligned,
                too_big,
                setup_without_slots,
            ] {
                assert!(invalid(recorder.decode_video(&bad)), "{bad:?}");
            }
            assert!(invalid(recorder.begin_query(&occlusion, 0, false)));
            assert!(invalid(recorder.reset_queries(&occlusion, 0, 1)));
            let copied = recorder.copy_query_results(&occlusion, (0, 1), (&results, 0), false);
            assert!(
                matches!(
                    copied,
                    Err(VulkanError::Command(CommandError::Invalid(
                        "query results are copied outside video coding"
                    )))
                ),
                "{copied:?}"
            );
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
        results,
        fixture,
    ));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_to_copy_statuses_to_a_buffer() {
    let name = "refuses_to_copy_statuses_to_a_buffer";
    let Some(test) = video_device(name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(status) = status_pool(name, &test, &fixture) else {
        return;
    };
    let desc = BufferDesc {
        name: "copied",
        size: 64,
        usage: vk::BufferUsageFlags::TRANSFER_DST,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    let copied = Buffer::new(&fixture.allocator, &desc).unwrap();
    let graphics = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&graphics, "copies").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: nothing else uses the query or the buffer, and the list is
    // never submitted.
    let copy = unsafe { recorder.copy_query_results(&status, (0, 1), (&copied, 0), false) };
    assert!(matches!(
        copy,
        Err(VulkanError::Query(QueryError::Invalid(
            "statuses are read on the host, not copied"
        )))
    ));
    drop(recorder.finish().unwrap());
    drop((pool, graphics, copied, status, fixture));
    test.finish();
}
