//! Video decoding: decoding pictures in a coding scope.

use ash::vk;

use super::recorder::require_usage;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::video::capabilities::decode_fns;
use crate::video::rules::check_slice_offsets;
use crate::video::{VideoCodec, VideoDecode, VideoDecodeCodec, VideoSession};

impl CommandRecorder<'_> {
    /// Decodes `decode.src` into `decode.dst` with the bound session. The
    /// picture is intra only: it neither refers to DPB pictures nor
    /// becomes one.
    ///
    /// # Safety
    ///
    /// The output is in its decode output layout, the bitstream range is
    /// ordered after its writes and holds the slices the offsets name, and
    /// the session's parameters hold the sets the picture names.
    pub unsafe fn decode_video(&mut self, decode: &VideoDecode<'_>) -> Result<(), VulkanError> {
        let fns = decode_fns(self.device_shared())?;
        let session = self
            .video_session
            .clone()
            .ok_or(CommandError::NotActive("video coding"))?;
        check_decode(&session, decode)?;
        let VideoDecodeCodec::H264 {
            picture,
            slice_offsets,
        } = decode.codec;
        let mut h264 = vk::VideoDecodeH264PictureInfoKHR::default()
            .std_picture_info(picture)
            .slice_offsets(slice_offsets);
        let info = vk::VideoDecodeInfoKHR::default()
            .src_buffer(decode.src.raw())
            .src_buffer_offset(decode.src_offset)
            .src_buffer_range(decode.src_range)
            .dst_picture_resource(decode.dst.raw())
            .push_next(&mut h264);
        // SAFETY: a scope with an intra-only decode session is active and
        // the decode checked; the caller vouches for layouts, ordering and
        // the bitstream's contents.
        unsafe { (fns.cmd_decode_video_khr)(self.raw(), &info) };
        self.retain(decode.src.clone());
        self.retain(decode.dst.view.clone());
        Ok(())
    }
}

/// Checks a decode against its session: the codec, the missing DPB, the
/// slices, the bitstream range and the output picture.
fn check_decode(session: &VideoSession, decode: &VideoDecode<'_>) -> Result<(), VulkanError> {
    let VideoDecodeCodec::H264 { slice_offsets, .. } = decode.codec;
    if !matches!(session.profile().codec, VideoCodec::DecodeH264 { .. }) {
        return Err(CommandError::Invalid("decodes use an H.264 decode session").into());
    }
    if session.max_dpb_slots() != 0 {
        return Err(
            CommandError::Invalid("intra-only decodes use a session without DPB slots").into(),
        );
    }
    check_slice_offsets(slice_offsets, decode.src_range)?;
    require_usage(
        decode.src,
        vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR,
        "VIDEO_DECODE_SRC_KHR",
    )?;
    session.check_bitstream(decode.src, decode.src_offset, decode.src_range)?;
    session.check_coded_extent(decode.dst.coded_extent)?;
    if !decode
        .dst
        .view
        .usage()
        .contains(vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR)
    {
        return Err(CommandError::MissingUsage("VIDEO_DECODE_DST_KHR").into());
    }
    Ok(())
}
