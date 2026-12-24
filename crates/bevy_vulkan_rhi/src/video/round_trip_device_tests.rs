//! Device test for an H.264 round trip: a frame encoded on the encode
//! queue decodes on the decode queue to nearly the frame encoded, using
//! the same parameter sets for both. Each side keeps the IDR picture in
//! one DPB slot, as H.264 keeps every IDR picture for reference.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::native::{StdVideoDecodeH264PictureInfo, StdVideoDecodeH264ReferenceInfo};

use super::decode_device_tests::{bitstream, output, status_pool, OUTPUT_USAGE};
use super::device_tests::{decode_fixture, decode_format, decode_profile, EXTENSIONS, RESET};
use super::encode_test_support::{
    encode_fixture, feedback_pool, plane_copy, profile as encode_profile, source_texels,
    whole_picture, Frame, SIDE,
};
use super::h264_test_sets::{idr_decode_picture, idr_decode_reference, pps, sps};
use super::{
    video_capabilities, VideoDecode, VideoDecodeCodec, VideoParameterSets, VideoReferenceSlot,
    VideoSession, VideoSessionDesc, VideoSessionParameters, VideoSetup,
};
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::commands::gate::assert_unmappable_while_pending;
use crate::commands::{CommandPool, CommandRecorder};
use crate::device_request::DeviceRequest;
use crate::image::{full_range, Image, ImageView, ImageViewDesc};
use crate::memory::MemoryUsage;
use crate::query::QueryPool;
use crate::queue_selection::QueueRole;
use crate::test_fixture::{read, Fixture};
use crate::test_support::{skip, support_for, test_device_with, TestDevice};

/// The most the decoded picture may differ from the source on average,
/// per sample, at the encoder's constant QP.
const MAX_MEAN_ERROR: f64 = 3.0;

/// A device with both an encode and a decode queue for H.264.
pub(super) fn round_trip_device(test_name: &'static str) -> Option<TestDevice> {
    support_for(test_name, &EXTENSIONS, &[])?;
    let mut request = DeviceRequest {
        queue_roles: alloc::vec![QueueRole::VideoEncode, QueueRole::VideoDecode],
        ..DeviceRequest::default()
    };
    request.extensions.extend(EXTENSIONS);
    test_device_with(test_name, &request)
}

/// Encodes the shared frame as a reference IDR picture at
/// `quality_level` and returns the bytes the encoder wrote.
fn encoded_frame(test: &TestDevice, quality_level: Option<u32>) -> Vec<u8> {
    let fixture = encode_fixture(test);
    let frame = Frame::with_reference(test, &fixture, quality_level);
    let feedback = feedback_pool(test);
    frame.encode_with_feedback(&fixture, &feedback);
    // SAFETY: the finished submission reset the query first.
    let results = unsafe { feedback.results(0, 1) }.unwrap();
    let [offset, written, status] = results[0].as_deref().unwrap() else {
        panic!("three values: {results:?}");
    };
    assert_eq!(*status, 1, "the encode completed");
    let start = usize::try_from(*offset).unwrap();
    let end = start + usize::try_from(*written).unwrap();
    read(&frame.output)[start..end].to_vec()
}

/// Where each slice NAL unit (types 1 and 5) starts in `bytes`, at its
/// three-byte start code.
fn slice_offsets(bytes: &[u8]) -> Vec<u32> {
    bytes
        .windows(4)
        .enumerate()
        .filter(|(_, window)| window[..3] == [0, 0, 1] && matches!(window[3] & 0x1f, 1 | 5))
        .map(|(offset, _)| u32::try_from(offset).unwrap())
        .collect()
}

/// `bytes` in a decode bitstream buffer, padded to the profile's size
/// alignment; returns the buffer and the padded range.
pub(super) fn upload_bitstream(
    test: &TestDevice,
    fixture: &Fixture,
    bytes: &[u8],
) -> (Arc<Buffer>, u64) {
    let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
    let alignment = caps.min_bitstream_buffer_size_alignment.max(1);
    let range = (bytes.len() as u64).next_multiple_of(alignment);
    let mut padded = bytes.to_vec();
    padded.resize(usize::try_from(range).unwrap(), 0);
    let buffer = bitstream(fixture, range);
    buffer.map().unwrap().write(0, &padded).unwrap();
    (buffer, range)
}

/// A one-slot decode session whose output picture is also its DPB
/// picture, with the parameter sets the encoder used.
pub(super) struct Decoder {
    pub(super) session: Arc<VideoSession>,
    pub(super) parameters: Arc<VideoSessionParameters>,
    pub(super) image: Arc<Image>,
    pub(super) view: Arc<ImageView>,
    picture: StdVideoDecodeH264PictureInfo,
    reference: StdVideoDecodeH264ReferenceInfo,
}

impl Decoder {
    /// The decoder, or `None` after a skip line when the device can't
    /// decode into the DPB picture itself.
    pub(super) fn new(test_name: &str, test: &TestDevice, fixture: &Fixture) -> Option<Self> {
        let caps = video_capabilities(&test.device, &decode_profile()).unwrap();
        let coincide = vk::VideoDecodeCapabilityFlagsKHR::DPB_AND_OUTPUT_COINCIDE;
        if !caps.decode_flags.contains(coincide) {
            skip(test_name, &"the decoder's output can't be its DPB picture");
            return None;
        }
        let usage = OUTPUT_USAGE | vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR;
        let format = decode_format(test, usage);
        let desc = VideoSessionDesc {
            name: "decode",
            profile: decode_profile(),
            flags: vk::VideoSessionCreateFlagsKHR::empty(),
            picture_format: format,
            max_coded_extent: vk::Extent2D {
                width: SIDE,
                height: SIDE,
            },
            reference_picture_format: format,
            max_dpb_slots: 1,
            max_active_reference_pictures: 1,
        };
        let session = VideoSession::new(&fixture.allocator, &fixture.timeline, &desc).unwrap();
        let sets = VideoParameterSets::H264 {
            max_sps: 1,
            max_pps: 1,
            sps: &[sps(SIDE, SIDE)],
            pps: &[pps()],
        };
        // SAFETY: the sets' pointers are null, and no flag calls for them.
        let parameters =
            unsafe { VideoSessionParameters::new(&session, "parameters", &sets, None) }.unwrap();
        let (image, view) = output(fixture, &desc, usage);
        Some(Self {
            session,
            parameters,
            image,
            view,
            picture: idr_decode_picture(true),
            reference: idr_decode_reference(),
        })
    }

    /// Decodes `range` bytes of `src`, whose slices start at `offsets`,
    /// into the DPB picture as slot 0.
    pub(super) fn decode<'a>(
        &'a self,
        src: &'a Arc<Buffer>,
        range: u64,
        offsets: &'a [u32],
    ) -> VideoDecode<'a> {
        VideoDecode {
            src,
            src_offset: 0,
            src_range: range,
            dst: whole_picture(&self.view),
            codec: VideoDecodeCodec::H264 {
                picture: &self.picture,
                slice_offsets: offsets,
                setup: Some(VideoSetup {
                    slot_index: 0,
                    picture: whole_picture(&self.view),
                    reference: &self.reference,
                }),
            },
        }
    }

    /// Records `decode`, measured by `status` when there is one.
    ///
    /// # Safety
    ///
    /// The DPB picture was readied for decoding earlier in the same list.
    unsafe fn record(
        &self,
        recorder: &mut CommandRecorder<'_>,
        decode: &VideoDecode<'_>,
        status: Option<&Arc<QueryPool>>,
    ) {
        let slots = [VideoReferenceSlot {
            slot_index: -1,
            picture: Some(whole_picture(&self.view)),
        }];
        // SAFETY: the query is reset before it begins, the session is
        // reset before it decodes, the setup picture is bound with slot -1,
        // and the caller readied it.
        unsafe {
            if let Some(status) = status {
                recorder.reset_queries(status, 0, 1).unwrap();
            }
            recorder
                .begin_video_coding(&self.session, Some(&self.parameters), &slots, None)
                .unwrap();
            recorder.control_video_coding(&RESET).unwrap();
            if let Some(status) = status {
                recorder.begin_query(status, 0, false).unwrap();
            }
            recorder.decode_video(decode).unwrap();
            if let Some(status) = status {
                recorder.end_query(status, 0).unwrap();
            }
        }
        recorder.end_video_coding().unwrap();
    }
}

/// Readies `image` for decoding into as a DPB picture.
///
/// # Safety
///
/// Nothing used the image before.
pub(super) unsafe fn ready_dpb(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>) {
    // SAFETY: the barrier orders the decode's write after nothing.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                full_range(image),
                &[],
                &[Access::VideoDecodeDpb],
                Contents::Discard,
            )
            .unwrap();
    }
}

/// Copies both planes of the decoded DPB picture into `readback`.
///
/// # Safety
///
/// The picture was decoded earlier in the same list.
unsafe fn copy_out(recorder: &mut CommandRecorder<'_>, image: &Arc<Image>, readback: &Arc<Buffer>) {
    let range = full_range(image);
    let regions = [
        plane_copy(vk::ImageAspectFlags::PLANE_0, 0, SIDE),
        plane_copy(
            vk::ImageAspectFlags::PLANE_1,
            u64::from(SIDE * SIDE),
            SIDE / 2,
        ),
    ];
    let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    // SAFETY: the barrier orders the copy after the decode's write, and the
    // buffer barrier orders the host's read after the copy.
    unsafe {
        recorder
            .image_barrier_on(
                image,
                range,
                &[Access::VideoDecodeDpb],
                &[Access::TransferRead],
                Contents::Keep,
            )
            .unwrap();
        recorder
            .copy_image_to_buffer(image, layout, readback, &regions)
            .unwrap();
    }
    recorder
        .buffer_barrier(readback, &[Access::TransferWrite], &[Access::HostRead])
        .unwrap();
}

fn mean_error(decoded: &[u8], source: &[u8]) -> f64 {
    let total: u64 = decoded
        .iter()
        .zip(source)
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum();
    total as f64 / source.len() as f64
}

/// Prints the encoded size and the mean errors, which the findings record.
#[expect(
    clippy::print_stdout,
    reason = "the device-test log keeps the round trip's size and error"
)]
fn report(encoded_len: usize, luma_error: f64, chroma_error: f64) {
    println!(
        "round trip: {encoded_len} bytes, mean error luma {luma_error:.2}, chroma {chroma_error:.2}"
    );
}

/// Checks the decoded picture is close to the source, plane by plane.
fn check_close(decoded: &[u8], source: &[u8], encoded_len: usize) {
    let luma = (SIDE * SIDE) as usize;
    let luma_error = mean_error(&decoded[..luma], &source[..luma]);
    let chroma_error = mean_error(&decoded[luma..], &source[luma..]);
    report(encoded_len, luma_error, chroma_error);
    assert!(luma_error <= MAX_MEAN_ERROR, "luma {luma_error}");
    assert!(chroma_error <= MAX_MEAN_ERROR, "chroma {chroma_error}");
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_what_the_encoder_wrote() {
    let test_name = "decodes_what_the_encoder_wrote";
    let Some(test) = round_trip_device(test_name) else {
        return;
    };
    check_round_trip(test_name, &test, None);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_a_frame_encoded_at_the_top_quality_level() {
    let test_name = "decodes_a_frame_encoded_at_the_top_quality_level";
    let Some(test) = round_trip_device(test_name) else {
        return;
    };
    let caps = video_capabilities(&test.device, &encode_profile()).unwrap();
    let top = caps.encode.max_quality_levels - 1;
    assert!(top > 0, "a level above 0");
    check_round_trip(test_name, &test, Some(top));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_decodes_source_stays_unmapped_until_it_is_read() {
    let test_name = "a_decodes_source_stays_unmapped_until_it_is_read";
    let Some(test) = round_trip_device(test_name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(test_name, &test, &fixture) else {
        return;
    };
    let encoded = encoded_frame(&test, None);
    let (src, range) = upload_bitstream(&test, &fixture, &encoded);
    let offsets = slice_offsets(&encoded);
    let decode = decoder.decode(&src, range, &offsets);
    assert_unmappable_while_pending(&test, &fixture.timeline, &[&src], |recorder| {
        // SAFETY: the DPB picture is readied before the decode.
        unsafe {
            ready_dpb(recorder, &decoder.image);
            decoder.record(recorder, &decode, None);
        }
    });
    drop((decoder, src, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_dpb_picture_is_its_own_output_through_another_view() {
    let test_name = "a_dpb_picture_is_its_own_output_through_another_view";
    let Some(test) = round_trip_device(test_name) else {
        return;
    };
    let fixture = decode_fixture(&test);
    let Some(decoder) = Decoder::new(test_name, &test, &fixture) else {
        return;
    };
    let (src, range) = upload_bitstream(&test, &fixture, &[0]);
    let whole = ImageViewDesc::whole(&decoder.image, vk::ImageViewType::TYPE_2D);
    let other_view = ImageView::new(&decoder.image, &whole).unwrap();
    let decode = VideoDecode {
        dst: whole_picture(&other_view),
        ..decoder.decode(&src, range, &[0])
    };
    let mut pool = CommandPool::new(&fixture.timeline, "decodes").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the DPB picture is readied before the decode, and the list,
    // whose bitstream holds no slice, is never submitted.
    unsafe {
        ready_dpb(&mut recorder, &decoder.image);
        decoder.record(&mut recorder, &decode, None);
    }
    drop(recorder.finish().unwrap());
    drop((pool, other_view, decoder, src, fixture));
    test.finish();
}

/// Checks the shared frame, encoded at `quality_level`, decodes to nearly
/// itself.
fn check_round_trip(test_name: &str, test: &TestDevice, quality_level: Option<u32>) {
    let fixture = decode_fixture(test);
    let Some(decoder) = Decoder::new(test_name, test, &fixture) else {
        return;
    };
    let encoded = encoded_frame(test, quality_level);
    let (src, range) = upload_bitstream(test, &fixture, &encoded);
    let source = source_texels();
    let readback = fixture.buffer(
        &alloc::vec![0; source.len()],
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryUsage::Readback,
    );
    let status = status_pool(test_name, test, &fixture);
    let offsets = slice_offsets(&encoded);
    let decode = decoder.decode(&src, range, &offsets);
    fixture.run(|recorder| {
        // SAFETY: the DPB picture is readied before the decode, which
        // comes before the copy out.
        unsafe {
            ready_dpb(recorder, &decoder.image);
            decoder.record(recorder, &decode, status.as_ref());
            copy_out(recorder, &decoder.image, &readback);
        }
    });
    if let Some(status) = &status {
        // SAFETY: the finished submission reset the query first.
        let results = unsafe { status.results(0, 1) }.unwrap();
        assert_eq!(results, [Some(alloc::vec![1])]);
    }
    check_close(&read(&readback), &source, encoded.len());
}
