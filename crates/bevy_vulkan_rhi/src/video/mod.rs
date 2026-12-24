//! Vulkan video (`VK_KHR_video_queue`): profiles, their capabilities and
//! formats, sessions with their memory, session parameters, and the
//! coding scope decode and encode commands record in.

mod bitstream;
#[expect(unsafe_code, reason = "queries video capabilities and formats")]
pub(crate) mod capabilities;
#[cfg(test)]
#[expect(unsafe_code, reason = "records decodes in device tests")]
mod decode_device_tests;
mod decode_types;
#[cfg(test)]
#[expect(unsafe_code, reason = "records video coding scopes in device tests")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records encodes in device tests")]
mod encode_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "reads raw encode feedback words")]
mod encode_feedback_canary;
#[cfg(test)]
#[expect(unsafe_code, reason = "records refused encodes in device tests")]
mod encode_limit_device_tests;
pub(crate) mod encode_rules;
#[cfg(test)]
mod encode_rules_tests;
pub(crate) mod encode_scope;
#[cfg(test)]
#[expect(unsafe_code, reason = "records uploads and encodes for device tests")]
mod encode_test_support;
mod encode_types;
#[cfg(test)]
#[expect(unsafe_code, reason = "makes session parameters in device tests")]
mod encoded_sets_device_tests;
mod h264_set_ids;
pub(crate) mod h264_slice_rules;
#[cfg(test)]
#[expect(unsafe_code, reason = "zeroes std-video structs for device tests")]
pub(crate) mod h264_test_sets;
#[cfg(test)]
#[expect(unsafe_code, reason = "records coding commands that are refused")]
mod other_device_tests;
#[expect(unsafe_code, reason = "makes and destroys session parameters")]
mod parameters;
#[cfg(test)]
#[expect(unsafe_code, reason = "records refused encodes and scopes")]
mod picture_device_tests;
pub(crate) mod picture_rules;
#[cfg(test)]
mod picture_rules_tests;
pub(crate) mod profile;
#[cfg(test)]
mod profile_list_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records refused coding in device tests")]
mod refusal_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records an encode and a decode in device tests")]
mod round_trip_device_tests;
pub(crate) mod rules;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records coding scopes in device tests")]
mod scope_device_tests;
#[expect(unsafe_code, reason = "makes sessions and binds their memory")]
pub(crate) mod session;
#[cfg(test)]
#[expect(unsafe_code, reason = "makes session parameters in device tests")]
mod session_refusal_device_tests;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records refused coding commands in device tests"
)]
mod unscoped_device_tests;

use alloc::sync::Arc;

pub use self::capabilities::{video_capabilities, video_formats};
pub use self::decode_types::{VideoDecode, VideoDecodeCodec};
pub use self::encode_types::{
    H264EncodeLimits, H264Slice, VideoCodingControl, VideoEncode, VideoEncodeCodec,
    VideoEncodeLimits, VideoRateControl, VideoRateLayer,
};
pub use self::parameters::{VideoParameterSets, VideoSessionParameters};
pub use self::session::VideoSession;

use ash::vk;
use ash::vk::native::{StdVideoH264ProfileIdc, StdVideoH265ProfileIdc};

use self::picture_rules::{PicturePlace, ViewedPicture};
use crate::image::ImageView;

/// A codec operation with its codec's profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    /// H.264 decoding.
    DecodeH264 {
        /// `profile_idc`, such as `STD_VIDEO_H264_PROFILE_IDC_HIGH`.
        profile_idc: StdVideoH264ProfileIdc,
        /// Progressive, or how interlaced fields are laid out.
        picture_layout: vk::VideoDecodeH264PictureLayoutFlagsKHR,
    },
    /// H.265 decoding.
    DecodeH265 {
        /// `general_profile_idc`, such as `STD_VIDEO_H265_PROFILE_IDC_MAIN`.
        profile_idc: StdVideoH265ProfileIdc,
    },
    /// H.264 encoding.
    EncodeH264 {
        /// `profile_idc`.
        profile_idc: StdVideoH264ProfileIdc,
    },
    /// H.265 encoding.
    EncodeH265 {
        /// `general_profile_idc`.
        profile_idc: StdVideoH265ProfileIdc,
    },
}

impl VideoCodec {
    /// The codec operation bit.
    pub fn operation(self) -> vk::VideoCodecOperationFlagsKHR {
        use vk::VideoCodecOperationFlagsKHR as Op;
        match self {
            Self::DecodeH264 { .. } => Op::DECODE_H264,
            Self::DecodeH265 { .. } => Op::DECODE_H265,
            Self::EncodeH264 { .. } => Op::ENCODE_H264,
            Self::EncodeH265 { .. } => Op::ENCODE_H265,
        }
    }

    /// Whether the operation decodes rather than encodes.
    pub fn is_decode(self) -> bool {
        matches!(self, Self::DecodeH264 { .. } | Self::DecodeH265 { .. })
    }
}

/// A video profile: a codec operation and the pictures it works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoProfile {
    /// The operation and codec profile.
    pub codec: VideoCodec,
    /// One chroma subsampling bit.
    pub chroma_subsampling: vk::VideoChromaSubsamplingFlagsKHR,
    /// One luma bit depth bit.
    pub luma_bit_depth: vk::VideoComponentBitDepthFlagsKHR,
    /// One chroma bit depth bit; empty for monochrome.
    pub chroma_bit_depth: vk::VideoComponentBitDepthFlagsKHR,
}

impl VideoProfile {
    /// `codec` on 8-bit 4:2:0 pictures.
    pub fn new(codec: VideoCodec) -> Self {
        Self {
            codec,
            chroma_subsampling: vk::VideoChromaSubsamplingFlagsKHR::TYPE_420,
            luma_bit_depth: vk::VideoComponentBitDepthFlagsKHR::TYPE_8,
            chroma_bit_depth: vk::VideoComponentBitDepthFlagsKHR::TYPE_8,
        }
    }
}

/// What the device can do with a [`VideoProfile`].
#[derive(Clone, Copy, Debug)]
pub struct VideoCapabilities {
    /// Protected content, separate reference images and the like.
    pub flags: vk::VideoCapabilityFlagsKHR,
    /// Alignment of bitstream buffer offsets.
    pub min_bitstream_buffer_offset_alignment: u64,
    /// Alignment of bitstream buffer ranges.
    pub min_bitstream_buffer_size_alignment: u64,
    /// The granularity pictures are read and written in.
    pub picture_access_granularity: vk::Extent2D,
    /// Smallest coded extent.
    pub min_coded_extent: vk::Extent2D,
    /// Largest coded extent.
    pub max_coded_extent: vk::Extent2D,
    /// Most DPB slots a session may have.
    pub max_dpb_slots: u32,
    /// Most reference pictures one operation may use.
    pub max_active_reference_pictures: u32,
    /// The codec std header the device implements, which sessions use.
    pub std_header_version: vk::ExtensionProperties,
    /// Decode capabilities; empty for encode profiles.
    pub decode_flags: vk::VideoDecodeCapabilityFlagsKHR,
    /// Encode capabilities and limits; all empty for decode profiles.
    pub encode: VideoEncodeLimits,
}

/// An image format the device takes for a video use, and what images in
/// it may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    /// The format.
    pub format: vk::Format,
    /// The image type.
    pub image_type: vk::ImageType,
    /// The tiling.
    pub tiling: vk::ImageTiling,
    /// Every usage images in the format may have.
    pub usage: vk::ImageUsageFlags,
    /// Create flags images in the format may have.
    pub create_flags: vk::ImageCreateFlags,
}

/// What a video session is made from.
#[derive(Clone, Copy, Debug)]
pub struct VideoSessionDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The profile it codes.
    pub profile: VideoProfile,
    /// Protected content, which needs the `protectedMemory` feature and
    /// the profile's capability; inline queries, which need
    /// `videoMaintenance1`; and, for encode sessions, letting the driver
    /// optimize parameters.
    pub flags: vk::VideoSessionCreateFlagsKHR,
    /// The format of decode output or encode input pictures.
    pub picture_format: vk::Format,
    /// The largest coded extent it handles.
    pub max_coded_extent: vk::Extent2D,
    /// The format of reference pictures; `UNDEFINED` without references.
    pub reference_picture_format: vk::Format,
    /// DPB slots; 0 exactly when `max_active_reference_pictures` is.
    pub max_dpb_slots: u32,
    /// Reference pictures one operation may use.
    pub max_active_reference_pictures: u32,
}

/// A picture in an image view that video coding reads or writes.
#[derive(Clone, Copy, Debug)]
pub struct VideoPicture<'a> {
    /// The view; video uses its whole image subresource.
    pub view: &'a Arc<ImageView>,
    /// Where the picture starts.
    pub coded_offset: vk::Offset2D,
    /// The picture's size.
    pub coded_extent: vk::Extent2D,
    /// The layer of the view the picture is in.
    pub base_array_layer: u32,
}

impl VideoPicture<'_> {
    /// The picture as Vulkan takes it.
    pub(crate) fn raw(&self) -> vk::VideoPictureResourceInfoKHR<'static> {
        vk::VideoPictureResourceInfoKHR::default()
            .coded_offset(self.coded_offset)
            .coded_extent(self.coded_extent)
            .base_array_layer(self.base_array_layer)
            .image_view_binding(self.view.raw())
    }

    /// Where the picture lies in its image.
    pub(crate) fn place(&self) -> PicturePlace {
        let range = self.view.range();
        PicturePlace {
            image: self.view.image().raw(),
            mip: range.base_mip_level,
            layer: range.base_array_layer.saturating_add(self.base_array_layer),
            offset: self.coded_offset,
            extent: self.coded_extent,
        }
    }

    /// The picture with what its view holds.
    pub(crate) fn viewed(&self) -> ViewedPicture {
        ViewedPicture {
            layer: self.base_array_layer,
            offset: self.coded_offset,
            extent: self.coded_extent,
            view_layers: self.view.layer_count(),
            view_extent: self.view.extent(),
            format: self.view.format(),
            usage: self.view.usage(),
        }
    }

    /// Whether `other` is the same picture, through this view or another:
    /// the same image subresource, offset and extent.
    pub(crate) fn same_as(&self, other: &VideoPicture<'_>) -> bool {
        self.place() == other.place()
    }
}

/// A picture a coding operation writes into a DPB slot, activating the
/// slot with it as a reference picture. `R` is the codec's reference
/// information.
#[derive(Clone, Copy, Debug)]
pub struct VideoSetup<'a, R> {
    /// The slot, below the session's DPB slot count.
    pub slot_index: u32,
    /// The picture, bound to the scope with slot index -1 when it begins.
    pub picture: VideoPicture<'a>,
    /// The codec's reference information for the picture.
    pub reference: &'a R,
}

/// A DPB slot a coding scope uses: an active slot with its picture, or a
/// picture that an operation in the scope will make active (`slot_index`
/// of -1).
#[derive(Clone, Copy, Debug)]
pub struct VideoReferenceSlot<'a> {
    /// The DPB slot, or -1 for one not yet active.
    pub slot_index: i32,
    /// The picture bound to the slot.
    pub picture: Option<VideoPicture<'a>>,
}
