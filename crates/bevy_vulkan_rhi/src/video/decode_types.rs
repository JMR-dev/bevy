//! What video decoding is described with: one picture's decode.

use alloc::sync::Arc;

use ash::vk::native::StdVideoDecodeH264PictureInfo;

use super::VideoPicture;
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
    },
}

/// One picture to decode, intra only: it neither uses nor makes reference
/// pictures, so its session has no DPB slots.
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
