//! Device tests for the profile lists buffers, images and format queries
//! take.

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_MAIN as MAIN;
use ash::vk::native::StdVideoH265ProfileIdc_STD_VIDEO_H265_PROFILE_IDC_MAIN as H265_MAIN;

use super::device_tests::{decode_fixture, decode_format, decode_profile, video_device};
use super::{video_formats, VideoCodec, VideoProfile};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::CommandError;
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc};
use crate::memory::{Lifetime, MemoryUsage};

const ONE_DECODE: &str = "profile lists name at most one decode profile";
const DPB: vk::ImageUsageFlags = vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR;

/// Two decode profiles, one more than a list may name.
fn two_decode_profiles() -> [VideoProfile; 2] {
    let main = VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: MAIN,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE,
    });
    [decode_profile(), main]
}

fn buffer_desc(usage: vk::BufferUsageFlags) -> BufferDesc<'static> {
    BufferDesc {
        name: "bitstream",
        size: 4096,
        usage,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    }
}

#[track_caller]
fn assert_refused<T: core::fmt::Debug>(result: Result<T, VulkanError>, expected: &str) {
    match result {
        Err(VulkanError::Command(CommandError::Invalid(why))) => assert_eq!(why, expected),
        other => panic!("refused as {expected:?}: {other:?}"),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn profile_lists_name_one_decode_profile() {
    let Some(test) = video_device("profile_lists_name_one_decode_profile") else {
        return;
    };
    let fixture = decode_fixture(&test);
    let profiles = two_decode_profiles();
    assert_refused(video_formats(&test.device, &profiles, DPB), ONE_DECODE);
    let source = buffer_desc(vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR);
    let buffer = Buffer::for_video(&fixture.allocator, &source, &profiles);
    assert_refused(buffer, ONE_DECODE);
    let desc = ImageDesc {
        video_profiles: &profiles,
        ..ImageDesc::new("dpb", decode_format(&test, DPB), DPB)
    };
    assert_refused(Image::new(&fixture.allocator, &desc), ONE_DECODE);
    assert_refused(Image::requirements(&fixture.allocator, &desc), ONE_DECODE);
    drop(fixture);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn video_usages_need_a_profile() {
    let Some(test) = video_device("video_usages_need_a_profile") else {
        return;
    };
    let fixture = decode_fixture(&test);
    for usage in [
        vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR,
        vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR,
    ] {
        let buffer = Buffer::new(&fixture.allocator, &buffer_desc(usage));
        assert_refused(buffer, "Buffer::for_video makes buffers with video usages");
    }
    let desc = ImageDesc::new("dpb", decode_format(&test, DPB), DPB);
    assert_refused(
        Image::new(&fixture.allocator, &desc),
        "images with video usages have a profile for each operation",
    );
    drop(fixture);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn image_profiles_need_their_codecs_extension() {
    let Some(test) = video_device("image_profiles_need_their_codecs_extension") else {
        return;
    };
    let fixture = decode_fixture(&test);
    let h265 = [VideoProfile::new(VideoCodec::DecodeH265 {
        profile_idc: H265_MAIN,
    })];
    let desc = ImageDesc {
        video_profiles: &h265,
        ..ImageDesc::new("dpb", decode_format(&test, DPB), DPB)
    };
    let made = Image::new(&fixture.allocator, &desc).map(drop);
    let measured = Image::requirements(&fixture.allocator, &desc).map(drop);
    for result in [made, measured] {
        assert!(
            matches!(
                result,
                Err(VulkanError::Command(CommandError::NeedsExtension(
                    "VK_KHR_video_decode_h265"
                )))
            ),
            "{result:?}"
        );
    }
    drop(fixture);
    test.finish();
}
