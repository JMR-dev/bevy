//! Device tests for the pictures encodes and coding scopes refuse.

use alloc::sync::Arc;

use ash::vk;

use super::encode_test_support::{
    disabled_rate_control, encode_device, encode_fixture, profile, whole_picture, Frame, SIDE,
};
use super::{VideoEncode, VideoEncodeCodec, VideoPicture, VideoReferenceSlot};
use crate::commands::CommandError;
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::test_fixture::Fixture;

const LAYER: &str = "a picture's layer is one its view covers";
const OFFSET: &str = "picture offsets are 0, or multiples of the profile's granularity";
const INSIDE: &str = "pictures lie inside their image";
const FORMAT: &str = "pictures have the session's format for their use";

/// A view of a `side` × `side` image made as `desc` otherwise says.
fn square_view(fixture: &Fixture, side: u32, desc: &ImageDesc<'_>) -> Arc<ImageView> {
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: side,
            height: side,
            depth: 1,
        },
        ..*desc
    };
    let image = Image::new(&fixture.allocator, &desc).unwrap();
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    ImageView::new(&image, &whole).unwrap()
}

/// A view of an image video coding has no use for.
pub(super) fn plain_view(fixture: &Fixture) -> Arc<ImageView> {
    let format = vk::Format::R8G8B8A8_UNORM;
    let desc = ImageDesc::new("plain", format, vk::ImageUsageFlags::SAMPLED);
    square_view(fixture, SIDE, &desc)
}

fn in_layer(picture: VideoPicture<'_>, base_array_layer: u32) -> VideoPicture<'_> {
    VideoPicture {
        base_array_layer,
        ..picture
    }
}

fn moved(picture: VideoPicture<'_>) -> VideoPicture<'_> {
    VideoPicture {
        coded_offset: vk::Offset2D { x: 3, y: 5 },
        ..picture
    }
}

#[track_caller]
fn assert_refused(result: Result<(), VulkanError>, expected: &str) {
    match result {
        Err(VulkanError::Command(CommandError::Invalid(why) | CommandError::MissingUsage(why))) => {
            assert_eq!(why, expected);
        }
        other => panic!("refused as {expected:?}: {other:?}"),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn encodes_refuse_unfit_sources() {
    let Some(test) = encode_device("encodes_refuse_unfit_sources") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let slices = frame.slices();
    let good = frame.encode(&slices);
    let format = good.src.view.format();
    let profiles = [profile()];
    let encoded = |usage| ImageDesc {
        video_profiles: &profiles,
        ..ImageDesc::new("encoded", format, usage)
    };
    let source_usage = vk::ImageUsageFlags::VIDEO_ENCODE_SRC_KHR;
    let small = square_view(&fixture, SIDE / 2, &encoded(source_usage));
    let plain = plain_view(&fixture);
    let dpb_only = vk::ImageUsageFlags::VIDEO_ENCODE_DPB_KHR;
    let unread = square_view(&fixture, SIDE, &encoded(dpb_only));
    let cases = [
        (in_layer(good.src, 7), LAYER),
        (moved(good.src), OFFSET),
        (whole_picture(&small), INSIDE),
        (whole_picture(&plain), FORMAT),
        (whole_picture(&unread), "VIDEO_ENCODE_SRC_KHR"),
    ];
    fixture.run(|recorder| {
        // SAFETY: the scope begun is reset and ended.
        unsafe {
            recorder
                .begin_video_coding(&frame.session, Some(&frame.parameters), &[], None)
                .unwrap();
            recorder
                .control_video_coding(&disabled_rate_control())
                .unwrap();
        }
        for (src, expected) in cases {
            // SAFETY: the encode is refused, so it records nothing.
            let encoded = unsafe { recorder.encode_video(&VideoEncode { src, ..good }) };
            assert_refused(encoded, expected);
        }
        recorder.end_video_coding().unwrap();
    });
    drop((small, plain, unread, frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn scopes_and_setups_refuse_unfit_reference_pictures() {
    let name = "scopes_and_setups_refuse_unfit_reference_pictures";
    let Some(test) = encode_device(name) else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::with_reference(&test, &fixture, None);
    let slices = frame.slices();
    let encode = frame.encode(&slices);
    let VideoEncodeCodec::H264 {
        picture,
        setup: Some(setup),
        ..
    } = encode.codec
    else {
        panic!("the frame is kept as a reference picture");
    };
    let dpb = setup.picture;
    let plain = plain_view(&fixture);
    let slot = |picture| VideoReferenceSlot {
        slot_index: -1,
        picture: Some(picture),
    };
    let bad = [
        (in_layer(dpb, 7), LAYER),
        (moved(dpb), OFFSET),
        (whole_picture(&plain), FORMAT),
        (encode.src, "VIDEO_ENCODE_DPB_KHR"),
    ];
    fixture.run(|recorder| {
        let mut begin = |slots: &[VideoReferenceSlot<'_>]| {
            // SAFETY: refused scopes record nothing; the one begun is reset.
            unsafe {
                recorder.begin_video_coding(&frame.session, Some(&frame.parameters), slots, None)
            }
        };
        for (picture, expected) in bad {
            assert_refused(begin(&[slot(picture)]), expected);
        }
        let twice = begin(&[slot(dpb), slot(dpb)]);
        assert_refused(twice, "a scope names each picture once");
        begin(&[]).unwrap();
        // SAFETY: a reset readies the new session.
        unsafe { recorder.control_video_coding(&disabled_rate_control()) }.unwrap();
        for (unfit, expected) in bad {
            let mut setup = setup;
            setup.picture = unfit;
            let codec = VideoEncodeCodec::H264 {
                picture,
                slices: &slices,
                setup: Some(setup),
            };
            // SAFETY: the encode is refused, so it records nothing.
            let encoded = unsafe { recorder.encode_video(&VideoEncode { codec, ..encode }) };
            assert_refused(encoded, expected);
        }
        recorder.end_video_coding().unwrap();
    });
    drop((plain, frame, fixture));
    test.finish();
}
