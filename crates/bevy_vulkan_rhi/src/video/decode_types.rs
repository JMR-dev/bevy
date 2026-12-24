//! What video decoding is described with: one picture's decode.

use alloc::sync::Arc;

use ash::vk::native::{StdVideoDecodeH264PictureInfo, StdVideoDecodeH264ReferenceInfo};

use super::{VideoPicture, VideoSetup};
use crate::buffer::Buffer;

/// The codec-specific part of a decode.
#[derive(Clone, Copy, Debug)]
pub enum VideoDecodeCodec<'a> {
    /// An H.264 picture and where its slices start.
    H264 {
        /// The picture's parameters, as its slice headers state them.
        picture: &'a StdVideoDecodeH264PictureInfo,
        /// Where each slice's NAL unit, start code included, begins,
        /// from the start of the bitstream range.
        slice_offsets: &'a [u32],
        /// Where the decoded picture is kept as a reference picture;
        /// required when the session has DPB slots. Its picture may be
        /// the output itself, as the device's decode flags allow.
        setup: Option<VideoSetup<'a, StdVideoDecodeH264ReferenceInfo>>,
    },
}

/// One intra-coded picture to decode. It refers to no other picture, and
/// becomes a reference picture when its codec names a setup slot.
#[derive(Clone, Copy, Debug)]
pub struct VideoDecode<'a> {
    /// The buffer holding the bitstream.
    pub src: &'a Arc<Buffer>,
    /// Where in `src` the bitstream starts.
    pub src_offset: u64,
    /// How many bytes from `src_offset` the bitstream takes.
    pub src_range: u64,
    /// The picture to decode into.
    pub dst: VideoPicture<'a>,
    /// The codec's picture parameters and slices.
    pub codec: VideoDecodeCodec<'a>,
}
