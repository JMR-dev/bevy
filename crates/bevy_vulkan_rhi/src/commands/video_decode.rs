//! Video decoding: decoding pictures in a coding scope.

use ash::vk;

use super::recorder::require_usage;
use super::video_coding::raw_setup_slot;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::video::capabilities::decode_fns;
use crate::video::rules::{check_decode_output, check_slice_offsets};
use crate::video::{VideoCodec, VideoDecode, VideoDecodeCodec, VideoSession};

impl CommandRecorder<'_> {
    /// Decodes `decode.src` into `decode.dst` with the bound session. The
    /// picture is intra coded, and kept as a reference picture in the
    /// setup slot its codec names, if any. An active query covers one
    /// decode.
    ///
    /// # Safety
    ///
    /// The output is in its decode output layout, or its DPB layout when
    /// it is also the setup picture; the bitstream range is ordered after
    /// its writes and holds the slices the offsets name; the session's
    /// parameters hold the sets the picture names. A setup picture is in
    /// its DPB layout and was bound, with slot index -1, when the scope
    /// began.
    pub unsafe fn decode_video(&mut self, decode: &VideoDecode<'_>) -> Result<(), VulkanError> {
        let decode_video = decode_fns(self.device_shared())?.cmd_decode_video_khr;
        let session = self
            .video_session
            .clone()
            .ok_or(CommandError::NotActive("video coding"))?;
        check_decode(&session, decode)?;
        self.queries.note_coding()?;
        let VideoDecodeCodec::H264 {
            picture,
            slice_offsets,
            setup,
        } = decode.codec;
        let setup_picture = setup.map(|setup| setup.picture.raw());
        let mut setup_codec = setup.map(|setup| {
            vk::VideoDecodeH264DpbSlotInfoKHR::default().std_reference_info(setup.reference)
        });
        let setup_slot = match (setup, &setup_picture, setup_codec.as_mut()) {
            (Some(setup), Some(raw), Some(codec)) => {
                Some(raw_setup_slot(setup.slot_index, raw, codec))
            }
            _ => None,
        };
        let mut h264 = vk::VideoDecodeH264PictureInfoKHR::default()
            .std_picture_info(picture)
            .slice_offsets(slice_offsets);
        let mut info = vk::VideoDecodeInfoKHR::default()
            .src_buffer(decode.src.raw())
            .src_buffer_offset(decode.src_offset)
            .src_buffer_range(decode.src_range)
            .dst_picture_resource(decode.dst.raw())
            .push_next(&mut h264);
        if let Some(setup_slot) = &setup_slot {
            info = info.setup_reference_slot(setup_slot);
        }
        // SAFETY: a scope with a decode session is active and the decode
        // checked; the caller vouches for layouts, ordering, the
        // bitstream's contents and the setup picture's binding.
        unsafe { decode_video(self.raw(), &info) };
        self.track_buffer(decode.src);
        self.retain(decode.dst.view.clone());
        if let Some(setup) = setup {
            self.retain(setup.picture.view.clone());
        }
        Ok(())
    }
}

/// Checks a decode against its session: the codec, the slices, the
/// bitstream range, the output picture and the setup slot.
fn check_decode(session: &VideoSession, decode: &VideoDecode<'_>) -> Result<(), VulkanError> {
    let VideoDecodeCodec::H264 {
        slice_offsets,
        setup,
        ..
    } = decode.codec;
    if !matches!(session.profile().codec, VideoCodec::DecodeH264 { .. }) {
        return Err(CommandError::Invalid("decodes use an H.264 decode session").into());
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
    session.check_setup(
        setup
            .as_ref()
            .map(|setup| (setup.slot_index, &setup.picture)),
    )?;
    let same = setup.map(|setup| setup.picture.same_as(&decode.dst));
    check_decode_output(session.capabilities().decode_flags, same)?;
    Ok(())
}
