//! Unit tests for the video profile, session and coding scope rules.

use ash::vk;
use ash::vk::native::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH;

use super::rules::{
    check_bitstream, check_coded_extent, check_decode_output, check_plain_buffer, check_profile,
    check_session, check_session_flags, check_setup, check_slice_offsets, check_slots,
    check_video_buffer, check_video_image, session_memory_usage, Bitstream, SlotUse,
};
use super::{VideoCapabilities, VideoCodec, VideoEncodeLimits, VideoProfile, VideoSessionDesc};
use crate::commands::CommandError;
use crate::memory::MemoryUsage;

use vk::VideoChromaSubsamplingFlagsKHR as Chroma;
use vk::VideoComponentBitDepthFlagsKHR as Depth;
use vk::VideoSessionCreateFlagsKHR as SessionFlags;

fn extent(width: u32, height: u32) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

fn profile() -> VideoProfile {
    VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: HIGH,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE,
    })
}

fn capabilities() -> VideoCapabilities {
    VideoCapabilities {
        flags: vk::VideoCapabilityFlagsKHR::empty(),
        min_bitstream_buffer_offset_alignment: 256,
        min_bitstream_buffer_size_alignment: 256,
        picture_access_granularity: extent(16, 16),
        min_coded_extent: extent(48, 16),
        max_coded_extent: extent(4096, 4096),
        max_dpb_slots: 17,
        max_active_reference_pictures: 16,
        std_header_version: vk::ExtensionProperties::default(),
        decode_flags: vk::VideoDecodeCapabilityFlagsKHR::DPB_AND_OUTPUT_COINCIDE,
        encode: VideoEncodeLimits::default(),
    }
}

fn desc() -> VideoSessionDesc<'static> {
    VideoSessionDesc {
        name: "decode",
        profile: profile(),
        flags: vk::VideoSessionCreateFlagsKHR::empty(),
        picture_format: vk::Format::G8_B8R8_2PLANE_420_UNORM,
        max_coded_extent: extent(64, 64),
        reference_picture_format: vk::Format::G8_B8R8_2PLANE_420_UNORM,
        max_dpb_slots: 2,
        max_active_reference_pictures: 1,
    }
}

fn invalid<T>(result: Result<T, CommandError>) -> bool {
    matches!(result, Err(CommandError::Invalid(_)))
}

#[test]
fn profiles_name_one_subsampling_and_one_depth_each() {
    assert!(check_profile(&profile()).is_ok());
    let two_samplings = VideoProfile {
        chroma_subsampling: Chroma::TYPE_420 | Chroma::TYPE_422,
        ..profile()
    };
    let no_luma = VideoProfile {
        luma_bit_depth: Depth::empty(),
        ..profile()
    };
    let two_chroma = VideoProfile {
        chroma_bit_depth: Depth::TYPE_8 | Depth::TYPE_10,
        ..profile()
    };
    for bad in [two_samplings, no_luma, two_chroma] {
        assert!(invalid(check_profile(&bad)), "{bad:?}");
    }
    let monochrome = VideoProfile {
        chroma_subsampling: Chroma::MONOCHROME,
        chroma_bit_depth: Depth::empty(),
        ..profile()
    };
    assert!(check_profile(&monochrome).is_ok());
}

/// Checks a session of `codec` with `flags`, on a device with the
/// `enabled` features and a profile with `capability_flags`.
fn check_flags(
    codec: VideoCodec,
    flags: SessionFlags,
    enabled: &[&str],
    capability_flags: vk::VideoCapabilityFlagsKHR,
) -> Result<(), CommandError> {
    let desc = VideoSessionDesc {
        profile: VideoProfile::new(codec),
        flags,
        ..desc()
    };
    let caps = VideoCapabilities {
        flags: capability_flags,
        ..capabilities()
    };
    check_session_flags(&desc, &caps, |feature| enabled.contains(&feature.name()))
}

#[test]
fn session_flags_need_their_features_and_the_profile() {
    let decode = profile().codec;
    let none = vk::VideoCapabilityFlagsKHR::empty();
    let protects = vk::VideoCapabilityFlagsKHR::PROTECTED_CONTENT;
    let both = SessionFlags::PROTECTED_CONTENT | SessionFlags::INLINE_QUERIES;
    let features = ["protectedMemory", "videoMaintenance1"];
    assert!(check_flags(decode, SessionFlags::empty(), &[], none).is_ok());
    assert!(check_flags(decode, both, &features, protects).is_ok());
    for (flags, needed) in [
        (SessionFlags::PROTECTED_CONTENT, "protectedMemory"),
        (SessionFlags::INLINE_QUERIES, "videoMaintenance1"),
    ] {
        assert!(matches!(
            check_flags(decode, flags, &[], protects),
            Err(CommandError::FeatureNotEnabled(feature)) if feature == needed
        ));
    }
    assert!(matches!(
        check_flags(decode, SessionFlags::PROTECTED_CONTENT, &features, none),
        Err(CommandError::Invalid(
            "protected sessions have a profile that codes protected content"
        ))
    ));
}

#[test]
fn session_flags_are_known_and_suit_the_operation() {
    let none = vk::VideoCapabilityFlagsKHR::empty();
    let optimize = SessionFlags::ALLOW_ENCODE_PARAMETER_OPTIMIZATIONS;
    let encode = VideoCodec::EncodeH264 { profile_idc: HIGH };
    assert!(check_flags(encode, optimize, &[], none).is_ok());
    assert!(matches!(
        check_flags(profile().codec, optimize, &[], none),
        Err(CommandError::Invalid(
            "only encode sessions allow parameter optimizations"
        ))
    ));
    let unknown = SessionFlags::from_raw(1 << 30);
    assert!(matches!(
        check_flags(encode, unknown, &[], none),
        Err(CommandError::Invalid("session flags are ones known here"))
    ));
}

#[test]
fn sessions_fit_the_profile_capabilities() {
    let caps = capabilities();
    assert!(check_session(&desc(), &caps).is_ok());
    for coded in [extent(32, 64), extent(64, 8), extent(8192, 64)] {
        let bad = VideoSessionDesc {
            max_coded_extent: coded,
            ..desc()
        };
        assert!(invalid(check_session(&bad, &caps)), "{coded:?}");
    }
    let slots = VideoSessionDesc {
        max_dpb_slots: 18,
        ..desc()
    };
    let active = VideoSessionDesc {
        max_active_reference_pictures: 17,
        ..desc()
    };
    for bad in [slots, active] {
        assert!(matches!(
            check_session(&bad, &caps),
            Err(CommandError::OverLimit { .. })
        ));
    }
}

#[test]
fn references_need_slots_and_a_format() {
    let caps = capabilities();
    let lopsided = VideoSessionDesc {
        max_active_reference_pictures: 0,
        ..desc()
    };
    assert!(invalid(check_session(&lopsided, &caps)));
    let formatless = VideoSessionDesc {
        reference_picture_format: vk::Format::UNDEFINED,
        ..desc()
    };
    assert!(invalid(check_session(&formatless, &caps)));
    let none = VideoSessionDesc {
        max_dpb_slots: 0,
        max_active_reference_pictures: 0,
        reference_picture_format: vk::Format::UNDEFINED,
        ..desc()
    };
    assert!(check_session(&none, &caps).is_ok());
}

#[test]
fn coding_scopes_use_distinct_slots_inside_the_session() {
    let min = extent(48, 16);
    let max = extent(64, 64);
    let slot = |index, coded| SlotUse { index, coded };
    let good = [slot(-1, Some(max)), slot(0, Some(min)), slot(1, None)];
    assert!(check_slots(&good, 2, min, max).is_ok());
    let past_end = [slot(2, None)];
    let repeated = [slot(0, None), slot(0, None)];
    let large = [slot(-1, Some(extent(80, 64)))];
    let small = [slot(-1, Some(extent(32, 16)))];
    for bad in [&past_end[..], &repeated, &large, &small] {
        assert!(invalid(check_slots(bad, 2, min, max)), "{bad:?}");
    }
    let unset = [slot(-1, Some(max)), slot(-1, Some(max))];
    assert!(check_slots(&unset, 2, min, max).is_ok());
}

#[test]
fn session_memory_goes_where_its_binding_allows() {
    use vk::MemoryPropertyFlags as P;
    // NVIDIA's types: none, device local, host coherent, host cached,
    // and device local and host visible.
    let types = [
        P::empty(),
        P::DEVICE_LOCAL,
        P::HOST_VISIBLE | P::HOST_COHERENT,
        P::HOST_VISIBLE | P::HOST_COHERENT | P::HOST_CACHED,
        P::DEVICE_LOCAL | P::HOST_VISIBLE | P::HOST_COHERENT,
    ];
    assert_eq!(
        session_memory_usage(0b0_0010, &types),
        Some(MemoryUsage::DeviceLocal)
    );
    assert_eq!(
        session_memory_usage(0b1_1010, &types),
        Some(MemoryUsage::DeviceLocal)
    );
    assert_eq!(
        session_memory_usage(0b0_1000, &types),
        Some(MemoryUsage::Readback)
    );
    assert_eq!(
        session_memory_usage(0b0_0100, &types),
        Some(MemoryUsage::Upload)
    );
    assert_eq!(session_memory_usage(0b0_0001, &types), None);
    assert_eq!(session_memory_usage(1 << 9, &types), None);
}

#[test]
fn video_buffers_name_a_profile_for_each_operation_they_serve() {
    use vk::BufferUsageFlags as U;
    let decode = VideoProfile::new(VideoCodec::DecodeH264 {
        profile_idc: HIGH,
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE,
    });
    let encode = VideoProfile::new(VideoCodec::EncodeH264 { profile_idc: HIGH });
    let good = [
        (U::VIDEO_ENCODE_DST_KHR, &[encode][..]),
        (U::VIDEO_DECODE_SRC_KHR | U::TRANSFER_DST, &[decode][..]),
        (
            U::VIDEO_DECODE_SRC_KHR | U::VIDEO_ENCODE_DST_KHR,
            &[decode, encode][..],
        ),
    ];
    for (usage, profiles) in good {
        assert!(check_video_buffer(usage, profiles).is_ok(), "{usage:?}");
    }
    let bad = [
        (U::VIDEO_ENCODE_DST_KHR, &[decode][..]),
        (U::VIDEO_DECODE_DST_KHR, &[encode][..]),
        (U::TRANSFER_DST, &[encode][..]),
        (U::VIDEO_ENCODE_DST_KHR, &[][..]),
    ];
    for (usage, profiles) in bad {
        assert!(
            matches!(
                check_video_buffer(usage, profiles),
                Err(CommandError::Invalid(_))
            ),
            "{usage:?}"
        );
    }
}

#[test]
fn bitstreams_are_aligned_ranges_of_their_buffer() {
    let range = |offset, size| Bitstream {
        offset,
        range: size,
        buffer_size: 4096,
        offset_alignment: 256,
        size_alignment: 256,
    };
    assert!(check_bitstream(&range(0, 4096)).is_ok());
    assert!(check_bitstream(&range(256, 1024)).is_ok());
    for bad in [
        range(100, 1024),
        range(0, 1000),
        range(4096, 0),
        range(3840, 512),
        range(0, 0),
    ] {
        assert!(invalid(check_bitstream(&bad)), "{bad:?}");
    }
}

#[test]
fn slices_start_inside_the_bitstream_range() {
    assert!(check_slice_offsets(&[0, 100, 900], 1024).is_ok());
    assert!(invalid(check_slice_offsets(&[], 1024)));
    assert!(invalid(check_slice_offsets(&[0, 1024], 1024)));
}

#[test]
fn coded_extents_are_within_the_session_range() {
    let (min, max) = (extent(48, 16), extent(4096, 4096));
    assert!(check_coded_extent(extent(48, 16), min, max).is_ok());
    assert!(check_coded_extent(extent(4096, 4096), min, max).is_ok());
    for bad in [extent(32, 256), extent(256, 8), extent(8192, 256)] {
        assert!(invalid(check_coded_extent(bad, min, max)), "{bad:?}");
    }
}

#[test]
fn sessions_with_dpb_slots_set_one_up_each_operation() {
    assert!(check_setup(None, 0).is_ok());
    assert!(check_setup(Some(0), 1).is_ok());
    assert!(check_setup(Some(16), 17).is_ok());
    assert!(invalid(check_setup(None, 1)));
    assert!(invalid(check_setup(Some(0), 0)));
    assert!(invalid(check_setup(Some(1), 1)));
}

#[test]
fn decode_outputs_coincide_with_or_differ_from_their_setup_as_allowed() {
    use vk::VideoDecodeCapabilityFlagsKHR as F;
    let both = F::DPB_AND_OUTPUT_COINCIDE | F::DPB_AND_OUTPUT_DISTINCT;
    for flags in [F::DPB_AND_OUTPUT_COINCIDE, F::DPB_AND_OUTPUT_DISTINCT, both] {
        assert!(check_decode_output(flags, None).is_ok(), "{flags:?}");
    }
    assert!(check_decode_output(F::DPB_AND_OUTPUT_COINCIDE, Some(true)).is_ok());
    assert!(check_decode_output(F::DPB_AND_OUTPUT_DISTINCT, Some(false)).is_ok());
    assert!(check_decode_output(both, Some(true)).is_ok());
    assert!(check_decode_output(both, Some(false)).is_ok());
    assert!(invalid(check_decode_output(
        F::DPB_AND_OUTPUT_COINCIDE,
        Some(false)
    )));
    assert!(invalid(check_decode_output(
        F::DPB_AND_OUTPUT_DISTINCT,
        Some(true)
    )));
}

/// A decode and an encode profile.
fn both_profiles() -> [VideoProfile; 2] {
    let encode = VideoProfile::new(VideoCodec::EncodeH264 { profile_idc: HIGH });
    [profile(), encode]
}

#[test]
fn profile_lists_name_at_most_one_decode_profile() {
    let [decode, encode] = both_profiles();
    let twice = [decode, decode, encode];
    let expected = "profile lists name at most one decode profile";
    let buffer = check_video_buffer(vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR, &twice);
    assert!(matches!(buffer, Err(CommandError::Invalid(why)) if why == expected));
    let dpb = vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR;
    let image = check_video_image(dpb, vk::ImageCreateFlags::empty(), &twice);
    assert!(matches!(image, Err(CommandError::Invalid(why)) if why == expected));
    let encodes = [encode, encode];
    assert!(check_video_buffer(vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR, &encodes).is_ok());
}

#[test]
fn buffers_without_profiles_have_no_video_usage() {
    use vk::BufferUsageFlags as U;
    assert!(check_plain_buffer(U::TRANSFER_SRC | U::STORAGE_BUFFER).is_ok());
    for video in [
        U::VIDEO_DECODE_SRC_KHR,
        U::VIDEO_DECODE_DST_KHR,
        U::VIDEO_ENCODE_SRC_KHR,
        U::VIDEO_ENCODE_DST_KHR,
    ] {
        let checked = check_plain_buffer(U::TRANSFER_DST | video);
        assert!(
            matches!(
                checked,
                Err(CommandError::Invalid(
                    "Buffer::for_video makes buffers with video usages"
                ))
            ),
            "{video:?}: {checked:?}"
        );
    }
}

#[test]
fn video_images_have_a_profile_for_each_operation() {
    use vk::ImageUsageFlags as U;
    let [decode, encode] = both_profiles();
    let none = vk::ImageCreateFlags::empty();
    let independent = vk::ImageCreateFlags::VIDEO_PROFILE_INDEPENDENT_KHR;
    let both = U::VIDEO_DECODE_DST_KHR | U::VIDEO_ENCODE_SRC_KHR;
    for (usage, flags, profiles) in [
        (U::SAMPLED, none, &[][..]),
        (U::VIDEO_DECODE_DST_KHR, none, &[decode]),
        (U::VIDEO_ENCODE_DPB_KHR, none, &[encode]),
        (both, none, &[decode, encode]),
        (both, independent, &[]),
    ] {
        let checked = check_video_image(usage, flags, profiles);
        assert!(checked.is_ok(), "{usage:?} {flags:?}: {checked:?}");
    }
    for (usage, profiles) in [
        (U::VIDEO_DECODE_DPB_KHR, &[][..]),
        (U::VIDEO_DECODE_DST_KHR, &[encode]),
        (U::VIDEO_ENCODE_SRC_KHR, &[decode]),
        (both, &[decode]),
    ] {
        let checked = check_video_image(usage, none, profiles);
        assert!(
            matches!(
                checked,
                Err(CommandError::Invalid(
                    "images with video usages have a profile for each operation"
                ))
            ),
            "{usage:?}: {checked:?}"
        );
    }
}

#[test]
fn profile_values_are_defined_ones() {
    use vk::VideoDecodeH264PictureLayoutFlagsKHR as Layout;
    let with_layout = |picture_layout| VideoProfile {
        codec: VideoCodec::DecodeH264 {
            profile_idc: HIGH,
            picture_layout,
        },
        ..profile()
    };
    for layout in [
        Layout::PROGRESSIVE,
        Layout::INTERLACED_INTERLEAVED_LINES,
        Layout::INTERLACED_SEPARATE_PLANES,
    ] {
        assert!(check_profile(&with_layout(layout)).is_ok(), "{layout:?}");
    }
    let both = Layout::INTERLACED_INTERLEAVED_LINES | Layout::INTERLACED_SEPARATE_PLANES;
    let sampling = VideoProfile {
        chroma_subsampling: Chroma::from_raw(1 << 4),
        ..profile()
    };
    let luma = VideoProfile {
        luma_bit_depth: Depth::from_raw(1 << 1),
        ..profile()
    };
    let chroma = VideoProfile {
        chroma_bit_depth: Depth::from_raw(1 << 1),
        ..profile()
    };
    let monochrome = VideoProfile {
        chroma_subsampling: Chroma::MONOCHROME,
        ..chroma
    };
    for bad in [with_layout(both), sampling, luma, chroma, monochrome] {
        assert!(invalid(check_profile(&bad)), "{bad:?}");
    }
}
