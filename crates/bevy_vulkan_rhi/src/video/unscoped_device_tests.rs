//! Device tests that video coding commands name the extension they lack, or
//! the coding scope they need.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::native::{StdVideoDecodeH264PictureInfo, StdVideoEncodeH264PictureInfo};

use super::device_tests::{decode_fixture, RESET};
use super::encode_test_support::whole_picture;
use super::h264_test_sets::{idr_decode_picture, idr_picture};
use super::picture_device_tests::plain_view;
use super::round_trip_device_tests::round_trip_device;
use super::{VideoDecode, VideoDecodeCodec, VideoEncode, VideoEncodeCodec};
use crate::buffer::Buffer;
use crate::commands::CommandError;
use crate::device_request::DeviceRequest;
use crate::image::ImageView;
use crate::memory::MemoryUsage;
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{test_device, test_device_offering};

/// A picture and bitstream buffer without video usages, for commands refused
/// before either is looked at.
struct Unfit {
    buffer: Arc<Buffer>,
    view: Arc<ImageView>,
    decoded: StdVideoDecodeH264PictureInfo,
    encoded: StdVideoEncodeH264PictureInfo,
}

impl Unfit {
    fn new(fixture: &Fixture) -> Self {
        let usage = vk::BufferUsageFlags::TRANSFER_SRC;
        Self {
            buffer: fixture.buffer(&[0; 16], usage, MemoryUsage::Upload),
            view: plain_view(fixture),
            decoded: idr_decode_picture(false),
            encoded: idr_picture(false),
        }
    }

    fn decode(&self) -> VideoDecode<'_> {
        VideoDecode {
            src: &self.buffer,
            src_offset: 0,
            src_range: 16,
            dst: whole_picture(&self.view),
            codec: VideoDecodeCodec::H264 {
                picture: &self.decoded,
                slice_offsets: &[0],
                setup: None,
            },
        }
    }

    fn encode(&self) -> VideoEncode<'_> {
        VideoEncode {
            dst: &self.buffer,
            dst_offset: 0,
            dst_range: 16,
            src: whole_picture(&self.view),
            codec: VideoEncodeCodec::H264 {
                picture: &self.encoded,
                slices: &[],
                setup: None,
            },
        }
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn coding_commands_need_a_scope() {
    let Some(test) = round_trip_device("coding_commands_need_a_scope") else {
        return;
    };
    let fixture = decode_fixture(&test);
    let unfit = Unfit::new(&fixture);
    fixture.run(|recorder| {
        // SAFETY: every command is refused before it records.
        let refused = unsafe {
            [
                recorder.control_video_coding(&RESET),
                recorder.decode_video(&unfit.decode()),
                recorder.encode_video(&unfit.encode()),
                recorder.end_video_coding(),
            ]
        };
        for result in refused {
            assert_refused(result, CommandError::NotActive("video coding"));
        }
    });
    drop((unfit, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decodes_and_encodes_need_their_queues_extension() {
    let name = "decodes_and_encodes_need_their_queues_extension";
    let mut request = DeviceRequest::default();
    request.extensions.push(ash::khr::video_queue::NAME);
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let unfit = Unfit::new(&fixture);
    fixture.run(|recorder| {
        // SAFETY: both commands are refused before they record.
        let (decoded, encoded) = unsafe {
            (
                recorder.decode_video(&unfit.decode()),
                recorder.encode_video(&unfit.encode()),
            )
        };
        assert_refused(
            decoded,
            CommandError::NeedsExtension("VK_KHR_video_decode_queue"),
        );
        assert_refused(
            encoded,
            CommandError::NeedsExtension("VK_KHR_video_encode_queue"),
        );
    });
    drop((unfit, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn coding_scopes_need_the_video_queue_extension() {
    let Some(test) = test_device("coding_scopes_need_the_video_queue_extension") else {
        return;
    };
    let fixture = Fixture::new(&test);
    fixture.run(|recorder| {
        assert_refused(
            recorder.end_video_coding(),
            CommandError::NeedsExtension("VK_KHR_video_queue"),
        );
    });
    drop(fixture);
    test.finish();
}
