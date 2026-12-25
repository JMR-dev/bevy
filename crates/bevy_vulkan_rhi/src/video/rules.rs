//! Rules for video profiles, sessions and coding scopes. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::{VideoCapabilities, VideoCodec, VideoProfile, VideoSessionDesc};
use crate::capabilities::capability::Feature;
use crate::commands::CommandError;
use crate::memory::MemoryUsage;

/// The usages of buffers that decodes read or write.
const DECODE_BUFFER: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR.as_raw()
        | vk::BufferUsageFlags::VIDEO_DECODE_DST_KHR.as_raw(),
);
/// The usages of buffers that encodes read or write.
const ENCODE_BUFFER: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::VIDEO_ENCODE_SRC_KHR.as_raw()
        | vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR.as_raw(),
);

/// Whether `depth` is one bit depth Vulkan defines.
fn is_depth(depth: vk::VideoComponentBitDepthFlagsKHR) -> bool {
    use vk::VideoComponentBitDepthFlagsKHR as Depth;
    matches!(depth, Depth::TYPE_8 | Depth::TYPE_10 | Depth::TYPE_12)
}

/// Checks a profile names one chroma subsampling, one bit depth for each
/// component it has and, to decode H.264, one picture layout, all of them
/// defined.
pub(crate) fn check_profile(profile: &VideoProfile) -> Result<(), CommandError> {
    use vk::VideoChromaSubsamplingFlagsKHR as Chroma;
    let chroma_depth = profile.chroma_bit_depth;
    let chroma_ok = match profile.chroma_subsampling {
        Chroma::MONOCHROME => chroma_depth.is_empty() || is_depth(chroma_depth),
        Chroma::TYPE_420 | Chroma::TYPE_422 | Chroma::TYPE_444 => is_depth(chroma_depth),
        _ => false,
    };
    if !chroma_ok || !is_depth(profile.luma_bit_depth) {
        return Err(CommandError::Invalid(
            "profiles name one chroma subsampling and one depth per component",
        ));
    }
    check_picture_layout(&profile.codec)
}

fn check_picture_layout(codec: &VideoCodec) -> Result<(), CommandError> {
    use vk::VideoDecodeH264PictureLayoutFlagsKHR as Layout;
    let VideoCodec::DecodeH264 { picture_layout, .. } = codec else {
        return Ok(());
    };
    match *picture_layout {
        Layout::PROGRESSIVE
        | Layout::INTERLACED_INTERLEAVED_LINES
        | Layout::INTERLACED_SEPARATE_PLANES => Ok(()),
        _ => Err(CommandError::Invalid(
            "H.264 profiles name one picture layout known here",
        )),
    }
}

/// Whether `extent` lies between `min` and `max` in both dimensions.
fn within(extent: vk::Extent2D, min: vk::Extent2D, max: vk::Extent2D) -> bool {
    (min.width..=max.width).contains(&extent.width)
        && (min.height..=max.height).contains(&extent.height)
}

/// Checks a session against its profile's capabilities. Formats and the
/// queue family are checked against the device apart.
pub(crate) fn check_session(
    desc: &VideoSessionDesc<'_>,
    caps: &VideoCapabilities,
) -> Result<(), CommandError> {
    if !within(
        desc.max_coded_extent,
        caps.min_coded_extent,
        caps.max_coded_extent,
    ) {
        return Err(CommandError::Invalid(
            "the coded extent is within the profile's range",
        ));
    }
    let limits = [
        ("maxDpbSlots", desc.max_dpb_slots, caps.max_dpb_slots),
        (
            "maxActiveReferencePictures",
            desc.max_active_reference_pictures,
            caps.max_active_reference_pictures,
        ),
    ];
    for (what, value, max) in limits {
        if value > max {
            return Err(CommandError::OverLimit { what, value, max });
        }
    }
    check_references(desc)
}

/// Checks a session's flags are ones this crate knows, whose features
/// are on, as `has` tells, and that its profile allows.
pub(crate) fn check_session_flags(
    desc: &VideoSessionDesc<'_>,
    caps: &VideoCapabilities,
    has: impl Fn(Feature) -> bool,
) -> Result<(), CommandError> {
    use vk::VideoSessionCreateFlagsKHR as F;
    let known = F::PROTECTED_CONTENT | F::INLINE_QUERIES | F::ALLOW_ENCODE_PARAMETER_OPTIMIZATIONS;
    if !known.contains(desc.flags) {
        return Err(CommandError::Invalid("session flags are ones known here"));
    }
    for (flag, feature) in [
        (F::PROTECTED_CONTENT, Feature::PROTECTED_MEMORY),
        (F::INLINE_QUERIES, Feature::VIDEO_MAINTENANCE1),
    ] {
        if desc.flags.contains(flag) && !has(feature) {
            return Err(CommandError::FeatureNotEnabled(feature.name()));
        }
    }
    let protects = vk::VideoCapabilityFlagsKHR::PROTECTED_CONTENT;
    if desc.flags.contains(F::PROTECTED_CONTENT) && !caps.flags.contains(protects) {
        return Err(CommandError::Invalid(
            "protected sessions have a profile that codes protected content",
        ));
    }
    let optimizes = desc.flags.contains(F::ALLOW_ENCODE_PARAMETER_OPTIMIZATIONS);
    if optimizes && desc.profile.codec.is_decode() {
        return Err(CommandError::Invalid(
            "only encode sessions allow parameter optimizations",
        ));
    }
    Ok(())
}

fn check_references(desc: &VideoSessionDesc<'_>) -> Result<(), CommandError> {
    let slots = desc.max_dpb_slots > 0;
    let references = desc.max_active_reference_pictures > 0;
    if slots != references {
        return Err(CommandError::Invalid(
            "DPB slots and active references are both 0 or neither",
        ));
    }
    let formatted = desc.reference_picture_format != vk::Format::UNDEFINED;
    if references && !formatted {
        return Err(CommandError::Invalid(
            "sessions with references name their format",
        ));
    }
    Ok(())
}

/// How a coding scope uses one DPB slot: its index (-1 for one not yet
/// active) and its picture's coded extent, if it names a picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SlotUse {
    pub index: i32,
    pub coded: Option<vk::Extent2D>,
}

/// Checks a scope's slots: active ones inside the session's `max_slots`
/// and named once, pictures between `min` and the session's `max`.
pub(crate) fn check_slots(
    slots: &[SlotUse],
    max_slots: u32,
    min: vk::Extent2D,
    max: vk::Extent2D,
) -> Result<(), CommandError> {
    let active = slots
        .iter()
        .filter_map(|slot| u32::try_from(slot.index).ok());
    let mut seen = Vec::new();
    for index in active {
        if index >= max_slots || seen.contains(&index) {
            return Err(CommandError::Invalid(
                "active slots are the session's, each named once",
            ));
        }
        seen.push(index);
    }
    let pictures = slots.iter().filter_map(|slot| slot.coded);
    if pictures.into_iter().any(|coded| !within(coded, min, max)) {
        return Err(CommandError::Invalid(
            "pictures are within the session's coded extents",
        ));
    }
    Ok(())
}

/// Checks a list names at most one decode profile.
pub(crate) fn check_profile_list(profiles: &[VideoProfile]) -> Result<(), CommandError> {
    let decodes = profiles.iter().filter(|profile| profile.codec.is_decode());
    if decodes.count() > 1 {
        return Err(CommandError::Invalid(
            "profile lists name at most one decode profile",
        ));
    }
    Ok(())
}

/// Whether `profiles` has a decode profile if `decodes`, and an encode one
/// if `encodes`.
fn serves(profiles: &[VideoProfile], decodes: bool, encodes: bool) -> bool {
    let has = |decode| {
        profiles
            .iter()
            .any(|profile| profile.codec.is_decode() == decode)
    };
    (!decodes || has(true)) && (!encodes || has(false))
}

/// Checks a buffer made with no profiles has no video usage.
pub(crate) fn check_plain_buffer(usage: vk::BufferUsageFlags) -> Result<(), CommandError> {
    if usage.intersects(DECODE_BUFFER | ENCODE_BUFFER) {
        return Err(CommandError::Invalid(
            "Buffer::for_video makes buffers with video usages",
        ));
    }
    Ok(())
}

/// Checks an image made for `profiles` has one for each operation `usage`
/// names, unless `flags` make it independent of them.
pub(crate) fn check_video_image(
    usage: vk::ImageUsageFlags,
    flags: vk::ImageCreateFlags,
    profiles: &[VideoProfile],
) -> Result<(), CommandError> {
    use vk::ImageUsageFlags as U;
    check_profile_list(profiles)?;
    let decodes = usage
        .intersects(U::VIDEO_DECODE_SRC_KHR | U::VIDEO_DECODE_DST_KHR | U::VIDEO_DECODE_DPB_KHR);
    let encodes = usage
        .intersects(U::VIDEO_ENCODE_SRC_KHR | U::VIDEO_ENCODE_DST_KHR | U::VIDEO_ENCODE_DPB_KHR);
    let independent = flags.contains(vk::ImageCreateFlags::VIDEO_PROFILE_INDEPENDENT_KHR);
    if !independent && !serves(profiles, decodes, encodes) {
        return Err(CommandError::Invalid(
            "images with video usages have a profile for each operation",
        ));
    }
    Ok(())
}

/// Checks a buffer made for `profiles` serves video as `usage` says: a
/// decode profile for each decode usage, an encode one for each encode
/// usage, no more than one decode profile, and some video usage at all.
pub(crate) fn check_video_buffer(
    usage: vk::BufferUsageFlags,
    profiles: &[VideoProfile],
) -> Result<(), CommandError> {
    check_profile_list(profiles)?;
    let decodes = usage.intersects(DECODE_BUFFER);
    let encodes = usage.intersects(ENCODE_BUFFER);
    if !(decodes || encodes) || !serves(profiles, decodes, encodes) {
        return Err(CommandError::Invalid(
            "video buffers have video usage and a profile for each operation",
        ));
    }
    Ok(())
}

/// Where a session memory binding goes: device-local memory if a type
/// it allows is, else cached host memory, else any host-visible memory.
/// `allowed` is the binding's memory type bits, `types` the flags of the
/// device's memory types. `None` when no allowed type fits any of those.
pub(crate) fn session_memory_usage(
    allowed: u32,
    types: &[vk::MemoryPropertyFlags],
) -> Option<MemoryUsage> {
    use vk::MemoryPropertyFlags as P;
    let allowed_flags: Vec<P> = types
        .iter()
        .enumerate()
        .filter(|&(index, _)| index < 32 && allowed & (1 << index) != 0)
        .map(|(_, &flags)| flags)
        .collect();
    let preferences = [
        (P::DEVICE_LOCAL, MemoryUsage::DeviceLocal),
        (P::HOST_VISIBLE | P::HOST_CACHED, MemoryUsage::Readback),
        (P::HOST_VISIBLE, MemoryUsage::Upload),
    ];
    preferences
        .into_iter()
        .find(|&(wanted, _)| allowed_flags.iter().any(|flags| flags.contains(wanted)))
        .map(|(_, usage)| usage)
}

/// Where a decode reads or an encode writes its bitstream, and the alignments the profile
/// asks for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bitstream {
    pub offset: u64,
    pub range: u64,
    pub buffer_size: u64,
    pub offset_alignment: u64,
    pub size_alignment: u64,
}

/// Checks a bitstream range is non-empty, aligned and inside its buffer.
pub(crate) fn check_bitstream(bitstream: &Bitstream) -> Result<(), CommandError> {
    let aligned = |value: u64, alignment: u64| alignment == 0 || value.is_multiple_of(alignment);
    let fits = bitstream.offset < bitstream.buffer_size
        && bitstream.range <= bitstream.buffer_size - bitstream.offset.min(bitstream.buffer_size);
    if bitstream.range == 0
        || !fits
        || !aligned(bitstream.offset, bitstream.offset_alignment)
        || !aligned(bitstream.range, bitstream.size_alignment)
    {
        return Err(CommandError::Invalid(
            "bitstreams are aligned, non-empty ranges of their buffer",
        ));
    }
    Ok(())
}

/// Checks a picture has slices, each starting inside the `range` bytes of
/// its bitstream.
pub(crate) fn check_slice_offsets(offsets: &[u32], range: u64) -> Result<(), CommandError> {
    if offsets.is_empty() || offsets.iter().any(|&offset| u64::from(offset) >= range) {
        return Err(CommandError::Invalid(
            "a picture has slices, each starting inside its bitstream range",
        ));
    }
    Ok(())
}

/// Checks a coding operation's setup slot: a session with DPB slots sets
/// one up every time, naming a slot it has; one without sets none up.
pub(crate) fn check_setup(setup: Option<u32>, max_dpb_slots: u32) -> Result<(), CommandError> {
    let fits = match setup {
        None => max_dpb_slots == 0,
        Some(slot) => slot < max_dpb_slots,
    };
    if !fits {
        return Err(CommandError::Invalid(
            "sessions with DPB slots set one of them up each operation; others set none up",
        ));
    }
    Ok(())
}

/// Checks a decode's output may be its setup picture or a picture of its
/// own, as `flags` allow; `same` says which it is, or `None` without a
/// setup picture.
pub(crate) fn check_decode_output(
    flags: vk::VideoDecodeCapabilityFlagsKHR,
    same: Option<bool>,
) -> Result<(), CommandError> {
    use vk::VideoDecodeCapabilityFlagsKHR as F;
    let allowed = match same {
        None => true,
        Some(true) => flags.contains(F::DPB_AND_OUTPUT_COINCIDE),
        Some(false) => flags.contains(F::DPB_AND_OUTPUT_DISTINCT),
    };
    if !allowed {
        return Err(CommandError::Invalid(
            "decode outputs coincide with or differ from their setup picture as the device allows",
        ));
    }
    Ok(())
}

/// Checks a picture's coded extent is between a session's `min` and `max`.
pub(crate) fn check_coded_extent(
    extent: vk::Extent2D,
    min: vk::Extent2D,
    max: vk::Extent2D,
) -> Result<(), CommandError> {
    let fits = (min.width..=max.width).contains(&extent.width)
        && (min.height..=max.height).contains(&extent.height);
    if !fits {
        return Err(CommandError::Invalid(
            "pictures are within the session's coded extents",
        ));
    }
    Ok(())
}
