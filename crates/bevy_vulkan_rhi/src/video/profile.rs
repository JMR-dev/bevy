//! `VkVideoProfileInfoKHR` chains for [`VideoProfile`]s: each profile
//! needs its codec's profile struct chained to it.

use alloc::vec::Vec;

use ash::vk;

use super::{VideoCodec, VideoProfile};

/// The codec-specific profile struct a profile chains.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CodecInfo {
    DecodeH264(vk::VideoDecodeH264ProfileInfoKHR<'static>),
    DecodeH265(vk::VideoDecodeH265ProfileInfoKHR<'static>),
    EncodeH264(vk::VideoEncodeH264ProfileInfoKHR<'static>),
    EncodeH265(vk::VideoEncodeH265ProfileInfoKHR<'static>),
}

impl CodecInfo {
    fn of(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::DecodeH264 {
                profile_idc,
                picture_layout,
            } => Self::DecodeH264(
                vk::VideoDecodeH264ProfileInfoKHR::default()
                    .std_profile_idc(profile_idc)
                    .picture_layout(picture_layout),
            ),
            VideoCodec::DecodeH265 { profile_idc } => Self::DecodeH265(
                vk::VideoDecodeH265ProfileInfoKHR::default().std_profile_idc(profile_idc),
            ),
            VideoCodec::EncodeH264 { profile_idc } => Self::EncodeH264(
                vk::VideoEncodeH264ProfileInfoKHR::default().std_profile_idc(profile_idc),
            ),
            VideoCodec::EncodeH265 { profile_idc } => Self::EncodeH265(
                vk::VideoEncodeH265ProfileInfoKHR::default().std_profile_idc(profile_idc),
            ),
        }
    }
}

/// The codec structs for `profiles`, which [`profile_infos`] chains.
pub(crate) fn codec_infos(profiles: &[VideoProfile]) -> Vec<CodecInfo> {
    profiles
        .iter()
        .map(|profile| CodecInfo::of(profile.codec))
        .collect()
}

/// A profile info per profile, each chaining its entry in `codecs`, which
/// [`codec_infos`] made from the same profiles.
pub(crate) fn profile_infos<'a>(
    profiles: &[VideoProfile],
    codecs: &'a mut [CodecInfo],
) -> Vec<vk::VideoProfileInfoKHR<'a>> {
    profiles
        .iter()
        .zip(codecs.iter_mut())
        .map(|(profile, codec)| {
            let info = vk::VideoProfileInfoKHR::default()
                .video_codec_operation(profile.codec.operation())
                .chroma_subsampling(profile.chroma_subsampling)
                .luma_bit_depth(profile.luma_bit_depth)
                .chroma_bit_depth(profile.chroma_bit_depth);
            match codec {
                CodecInfo::DecodeH264(next) => info.push_next(next),
                CodecInfo::DecodeH265(next) => info.push_next(next),
                CodecInfo::EncodeH264(next) => info.push_next(next),
                CodecInfo::EncodeH265(next) => info.push_next(next),
            }
        })
        .collect()
}
