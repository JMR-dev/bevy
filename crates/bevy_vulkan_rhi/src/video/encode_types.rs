//! What video encoding is described with: the device's encode limits,
//! rate control, coding control and one picture's encode.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::native::{
    StdVideoEncodeH264PictureInfo, StdVideoEncodeH264ReferenceInfo, StdVideoEncodeH264SliceHeader,
};

use super::{VideoPicture, VideoSetup};
use crate::buffer::Buffer;

/// What the device's encoder can do with a profile; all empty for decode
/// profiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoEncodeLimits {
    /// Precedes-externally-encoded-bytes, insufficient-buffer reporting
    /// and the like.
    pub flags: vk::VideoEncodeCapabilityFlagsKHR,
    /// The rate control modes besides `DEFAULT`.
    pub rate_control_modes: vk::VideoEncodeRateControlModeFlagsKHR,
    /// Most rate control layers.
    pub max_rate_control_layers: u32,
    /// Highest bitrate, in bits per second.
    pub max_bitrate: u64,
    /// Quality levels, numbered from 0.
    pub max_quality_levels: u32,
    /// The granularity source pictures are read in.
    pub input_image_granularity: vk::Extent2D,
    /// What encode feedback queries may report.
    pub feedback_flags: vk::VideoEncodeFeedbackFlagsKHR,
}

/// One rate control layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoRateLayer {
    /// Target bitrate, in bits per second.
    pub average_bitrate: u64,
    /// Peak bitrate, in bits per second; equal to the average for CBR.
    pub max_bitrate: u64,
    /// Frames per second as numerator and denominator.
    pub frame_rate: (u32, u32),
}

/// How the encoder controls the bitrate.
#[derive(Clone, Copy, Debug)]
pub struct VideoRateControl<'a> {
    /// `DEFAULT`, `DISABLED` (constant QP), `CBR` or `VBR`.
    pub mode: vk::VideoEncodeRateControlModeFlagsKHR,
    /// The layers: none for `DEFAULT` and `DISABLED`, some for the rest.
    pub layers: &'a [VideoRateLayer],
    /// The leaky bucket's size, in milliseconds of the bitrate.
    pub virtual_buffer_size_ms: u32,
    /// How full the bucket starts, in milliseconds.
    pub initial_virtual_buffer_size_ms: u32,
}

/// What [`crate::commands::CommandRecorder::control_video_coding`] changes.
#[derive(Clone, Copy, Debug, Default)]
pub struct VideoCodingControl<'a> {
    /// Resets the session, deactivating every DPB slot.
    pub reset: bool,
    /// Sets an encode session's rate control.
    pub rate_control: Option<VideoRateControl<'a>>,
    /// Sets an encode session's quality level. Later encodes need
    /// parameters made for that level; a reset returns it to 0.
    pub quality_level: Option<u32>,
}

/// One H.264 slice: its header and, with rate control disabled, its QP.
#[derive(Clone, Copy, Debug)]
pub struct H264Slice<'a> {
    /// The slice header.
    pub header: &'a StdVideoEncodeH264SliceHeader,
    /// The QP with rate control disabled; 0 otherwise.
    pub constant_qp: i32,
}

/// The codec-specific part of an encode.
#[derive(Clone, Copy, Debug)]
pub enum VideoEncodeCodec<'a> {
    /// An H.264 picture and its slices.
    H264 {
        /// The picture's parameters.
        picture: &'a StdVideoEncodeH264PictureInfo,
        /// Its slices, in order.
        slices: &'a [H264Slice<'a>],
        /// Where the reconstructed picture is kept as a reference picture;
        /// required when the session has DPB slots.
        setup: Option<VideoSetup<'a, StdVideoEncodeH264ReferenceInfo>>,
    },
}

/// One intra-coded picture to encode. It refers to no other picture, and
/// becomes a reference picture when its codec names a setup slot.
#[derive(Clone, Copy, Debug)]
pub struct VideoEncode<'a> {
    /// The buffer the bitstream goes into.
    pub dst: &'a Arc<Buffer>,
    /// Where in `dst` the bitstream starts.
    pub dst_offset: u64,
    /// How many bytes from `dst_offset` the bitstream may use.
    pub dst_range: u64,
    /// The picture to encode.
    pub src: VideoPicture<'a>,
    /// The codec's picture and slice parameters.
    pub codec: VideoEncodeCodec<'a>,
}
