//! What the device can do with a video profile: its capabilities, the
//! image formats each use takes, and which queue families code it.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use super::profile::{codec_infos, profile_infos};
use super::rules::{check_profile, check_profile_list, check_video_image};
use super::{
    H264EncodeLimits, VideoCapabilities, VideoCodec, VideoEncodeLimits, VideoFormat, VideoProfile,
};
use crate::commands::CommandError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::two_call::enumerate;

/// `VK_KHR_video_queue`'s device functions, if it is enabled.
pub(crate) fn video_fns(
    device: &DeviceShared,
) -> Result<&ash::khr::video_queue::DeviceFn, CommandError> {
    device
        .extension_fns
        .video_queue
        .as_ref()
        .map(ash::khr::video_queue::Device::fp)
        .ok_or(CommandError::NeedsExtension("VK_KHR_video_queue"))
}

/// `VK_KHR_video_decode_queue`'s call, or an error naming it.
pub(crate) fn decode_fns(
    device: &DeviceShared,
) -> Result<&ash::khr::video_decode_queue::DeviceFn, CommandError> {
    device
        .extension_fns
        .video_decode_queue
        .as_ref()
        .map(ash::khr::video_decode_queue::Device::fp)
        .ok_or(CommandError::NeedsExtension("VK_KHR_video_decode_queue"))
}

/// `VK_KHR_video_encode_queue`'s calls, or an error naming it.
pub(crate) fn encode_fns(
    device: &DeviceShared,
) -> Result<&ash::khr::video_encode_queue::DeviceFn, CommandError> {
    device
        .extension_fns
        .video_encode_queue
        .as_ref()
        .map(ash::khr::video_encode_queue::Device::fp)
        .ok_or(CommandError::NeedsExtension("VK_KHR_video_encode_queue"))
}

/// The extension a codec operation needs, and its name for errors.
fn codec_extension(codec: VideoCodec) -> (&'static CStr, &'static str) {
    match codec {
        VideoCodec::DecodeH264 { .. } => (
            ash::khr::video_decode_h264::NAME,
            "VK_KHR_video_decode_h264",
        ),
        VideoCodec::DecodeH265 { .. } => (
            ash::khr::video_decode_h265::NAME,
            "VK_KHR_video_decode_h265",
        ),
        VideoCodec::EncodeH264 { .. } => (
            ash::khr::video_encode_h264::NAME,
            "VK_KHR_video_encode_h264",
        ),
        VideoCodec::EncodeH265 { .. } => (
            ash::khr::video_encode_h265::NAME,
            "VK_KHR_video_encode_h265",
        ),
    }
}

/// Checks the video queue and `profile`'s codec extensions are enabled,
/// and the profile is well formed.
pub(crate) fn check_codec(
    device: &DeviceShared,
    profile: &VideoProfile,
) -> Result<(), CommandError> {
    video_fns(device)?;
    let (extension, name) = codec_extension(profile.codec);
    if !device.enabled_extensions().contains(&extension) {
        return Err(CommandError::NeedsExtension(name));
    }
    check_profile(profile)
}

/// Checks an image of `usage` and `flags` is made for `profiles` that
/// serve it, whose codec extensions are enabled.
pub(crate) fn check_image_profiles(
    device: &DeviceShared,
    usage: vk::ImageUsageFlags,
    flags: vk::ImageCreateFlags,
    profiles: &[VideoProfile],
) -> Result<(), CommandError> {
    check_video_image(usage, flags, profiles)?;
    profiles
        .iter()
        .try_for_each(|profile| check_codec(device, profile))
}

fn instance_fns(device: &DeviceShared) -> ash::khr::video_queue::Instance {
    let instance = &device.instance;
    ash::khr::video_queue::Instance::new(&instance.entry, &instance.instance)
}

/// What the device can do with `profile`. Fails with the driver's error
/// for profiles it doesn't support.
pub fn video_capabilities(
    device: &DeviceShared,
    profile: &VideoProfile,
) -> Result<VideoCapabilities, VulkanError> {
    check_codec(device, profile)?;
    match profile.codec {
        VideoCodec::DecodeH264 { .. } => query(
            device,
            profile,
            &mut vk::VideoDecodeH264CapabilitiesKHR::default(),
        ),
        VideoCodec::DecodeH265 { .. } => query(
            device,
            profile,
            &mut vk::VideoDecodeH265CapabilitiesKHR::default(),
        ),
        VideoCodec::EncodeH264 { .. } => {
            let mut h264 = vk::VideoEncodeH264CapabilitiesKHR::default();
            let mut found = query(device, profile, &mut h264)?;
            found.encode.h264 = h264_limits(&h264);
            Ok(found)
        }
        VideoCodec::EncodeH265 { .. } => query(
            device,
            profile,
            &mut vk::VideoEncodeH265CapabilitiesKHR::default(),
        ),
    }
}

/// What picture offsets are multiples of with `profile`: 0, so only an
/// offset of 0 will do, except where H.264 decodes put the fields of
/// interlaced pictures in separate planes.
pub(crate) fn picture_offset_granularity(
    device: &DeviceShared,
    profile: &VideoProfile,
) -> Result<vk::Offset2D, VulkanError> {
    let separate = vk::VideoDecodeH264PictureLayoutFlagsKHR::INTERLACED_SEPARATE_PLANES;
    match profile.codec {
        VideoCodec::DecodeH264 { picture_layout, .. } if picture_layout == separate => {
            let mut h264 = vk::VideoDecodeH264CapabilitiesKHR::default();
            query(device, profile, &mut h264)?;
            Ok(h264.field_offset_granularity)
        }
        _ => Ok(vk::Offset2D::default()),
    }
}

/// Queries `profile`'s capabilities with its codec's struct `codec`, and
/// the decode or encode struct, chained as the query requires.
fn query<C: vk::ExtendsVideoCapabilitiesKHR>(
    device: &DeviceShared,
    profile: &VideoProfile,
    codec: &mut C,
) -> Result<VideoCapabilities, VulkanError> {
    let profiles = [*profile];
    let mut codecs = codec_infos(&profiles);
    let infos = profile_infos(&profiles, &mut codecs);
    let mut decode = vk::VideoDecodeCapabilitiesKHR::default();
    let mut encode = vk::VideoEncodeCapabilitiesKHR::default();
    let mut caps = vk::VideoCapabilitiesKHR::default().push_next(codec);
    caps = if profile.codec.is_decode() {
        caps.push_next(&mut decode)
    } else {
        caps.push_next(&mut encode)
    };
    let get = instance_fns(device)
        .fp()
        .get_physical_device_video_capabilities_khr;
    // SAFETY: the physical device belongs to the instance the table came
    // from, and `caps` chains the structs the profile's operation needs.
    unsafe { get(device.physical_device(), &infos[0], &mut caps) }
        .result()
        .during("vkGetPhysicalDeviceVideoCapabilitiesKHR")?;
    let mut found = VideoCapabilities {
        flags: caps.flags,
        min_bitstream_buffer_offset_alignment: caps.min_bitstream_buffer_offset_alignment,
        min_bitstream_buffer_size_alignment: caps.min_bitstream_buffer_size_alignment,
        picture_access_granularity: caps.picture_access_granularity,
        min_coded_extent: caps.min_coded_extent,
        max_coded_extent: caps.max_coded_extent,
        max_dpb_slots: caps.max_dpb_slots,
        max_active_reference_pictures: caps.max_active_reference_pictures,
        std_header_version: caps.std_header_version,
        decode_flags: vk::VideoDecodeCapabilityFlagsKHR::empty(),
        encode: VideoEncodeLimits::default(),
    };
    found.decode_flags = decode.flags;
    if !profile.codec.is_decode() {
        found.encode = encode_limits(&encode);
    }
    Ok(found)
}

fn encode_limits(encode: &vk::VideoEncodeCapabilitiesKHR<'_>) -> VideoEncodeLimits {
    VideoEncodeLimits {
        flags: encode.flags,
        rate_control_modes: encode.rate_control_modes,
        max_rate_control_layers: encode.max_rate_control_layers,
        max_bitrate: encode.max_bitrate,
        max_quality_levels: encode.max_quality_levels,
        input_image_granularity: encode.encode_input_picture_granularity,
        feedback_flags: encode.supported_encode_feedback_flags,
        h264: H264EncodeLimits::default(),
    }
}

fn h264_limits(h264: &vk::VideoEncodeH264CapabilitiesKHR<'_>) -> H264EncodeLimits {
    H264EncodeLimits {
        flags: h264.flags,
        max_slice_count: h264.max_slice_count,
        min_qp: h264.min_qp,
        max_qp: h264.max_qp,
        requires_gop_remaining_frames: h264.requires_gop_remaining_frames == vk::TRUE,
    }
}

/// The image formats the device takes for images used as `usage` with
/// every one of `profiles`, of which one at most decodes.
pub fn video_formats(
    device: &DeviceShared,
    profiles: &[VideoProfile],
    usage: vk::ImageUsageFlags,
) -> Result<Vec<VideoFormat>, VulkanError> {
    if profiles.is_empty() {
        return Err(CommandError::Invalid("formats are asked for at least one profile").into());
    }
    check_profile_list(profiles)?;
    for profile in profiles {
        check_codec(device, profile)?;
    }
    let mut codecs = codec_infos(profiles);
    let infos = profile_infos(profiles, &mut codecs);
    let mut list = vk::VideoProfileListInfoKHR::default().profiles(&infos);
    let info = vk::PhysicalDeviceVideoFormatInfoKHR::default()
        .image_usage(usage)
        .push_next(&mut list);
    let get = instance_fns(device)
        .fp()
        .get_physical_device_video_format_properties_khr;
    let raw = enumerate(
        "vkGetPhysicalDeviceVideoFormatPropertiesKHR",
        |count, formats: *mut vk::VideoFormatPropertiesKHR<'static>| {
            // SAFETY: the physical device belongs to the instance the table
            // came from, and `formats` is null or holds `count` entries.
            unsafe { get(device.physical_device(), &info, count, formats) }
        },
    )?;
    Ok(raw
        .iter()
        .map(|format| VideoFormat {
            format: format.format,
            image_type: format.image_type,
            tiling: format.image_tiling,
            usage: format.image_usage_flags,
            create_flags: format.image_create_flags,
        })
        .collect())
}

/// What a queue family offers video coding.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FamilyVideo {
    /// The codec operations its queues perform.
    pub operations: vk::VideoCodecOperationFlagsKHR,
    /// Whether its queues support result status queries.
    pub result_status: bool,
}

/// What queues of `family` offer video coding; nothing for a family the
/// device doesn't have.
pub(crate) fn family_video(device: &DeviceShared, family: u32) -> FamilyVideo {
    let index = usize::try_from(family).unwrap_or(usize::MAX);
    family_videos(device)
        .get(index)
        .copied()
        .unwrap_or_default()
}

/// What each of the device's queue families offers video coding, by index.
pub(crate) fn family_videos(device: &DeviceShared) -> Vec<FamilyVideo> {
    let instance = &device.instance.instance;
    let physical = device.physical_device();
    // SAFETY: the physical device belongs to this instance.
    let count = unsafe { instance.get_physical_device_queue_family_properties2_len(physical) };
    let mut video = alloc::vec![vk::QueueFamilyVideoPropertiesKHR::default(); count];
    let mut status = alloc::vec![vk::QueueFamilyQueryResultStatusPropertiesKHR::default(); count];
    let mut families: Vec<_> = video
        .iter_mut()
        .zip(status.iter_mut())
        .map(|(video, status)| {
            vk::QueueFamilyProperties2::default()
                .push_next(video)
                .push_next(status)
        })
        .collect();
    // SAFETY: each entry chains only its own properties, and the device
    // supports the video queue extension that defines them.
    unsafe { instance.get_physical_device_queue_family_properties2(physical, &mut families) };
    drop(families);
    video
        .iter()
        .zip(&status)
        .map(|(video, status)| FamilyVideo {
            operations: video.video_codec_operations,
            result_status: status.query_result_status_support == vk::TRUE,
        })
        .collect()
}
