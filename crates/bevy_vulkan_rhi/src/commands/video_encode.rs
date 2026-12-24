//! Video encoding: encoding pictures in a coding scope, the rate control
//! that scopes begin with and controls change, and the queries encoding
//! scopes allow.

use alloc::vec::Vec;

use ash::vk;

use super::video_coding::raw_setup_slot;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::non_empty::non_empty;
use crate::video::capabilities::encode_fns;
use crate::video::h264_slice_rules::{check_h264_picture, check_h264_slices};
use crate::video::session::PictureRole;
use crate::video::{VideoCodec, VideoEncode, VideoEncodeCodec, VideoRateControl, VideoSession};

/// The raw layers of `rate_control`, which [`raw_rate_control`] points
/// at.
pub(super) fn raw_layers(
    rate_control: &VideoRateControl<'_>,
) -> Vec<vk::VideoEncodeRateControlLayerInfoKHR<'static>> {
    rate_control
        .layers
        .iter()
        .map(|layer| {
            vk::VideoEncodeRateControlLayerInfoKHR::default()
                .average_bitrate(layer.average_bitrate)
                .max_bitrate(layer.max_bitrate)
                .frame_rate_numerator(layer.frame_rate.0)
                .frame_rate_denominator(layer.frame_rate.1)
        })
        .collect()
}

/// `rate_control` as Vulkan takes it, with its `layers` from
/// [`raw_layers`], or a null `pLayers` when there are none.
pub(super) fn raw_rate_control<'a>(
    rate_control: &VideoRateControl<'_>,
    layers: &'a [vk::VideoEncodeRateControlLayerInfoKHR<'static>],
) -> vk::VideoEncodeRateControlInfoKHR<'a> {
    let mut info = vk::VideoEncodeRateControlInfoKHR::default()
        .rate_control_mode(rate_control.mode)
        .virtual_buffer_size_in_ms(rate_control.virtual_buffer_size_ms)
        .initial_virtual_buffer_size_in_ms(rate_control.initial_virtual_buffer_size_ms);
    // A null `pLayers` when there are none; see "Empty arrays are null"
    // in `device/workarounds.rs`.
    if let Some(layers) = non_empty(layers) {
        info = info.layers(layers);
    }
    info
}

/// The session as an encode session, or an error.
pub(super) fn encode_session(session: &VideoSession) -> Result<&VideoSession, CommandError> {
    if session.profile().codec.is_decode() {
        return Err(CommandError::Invalid(
            "rate control, quality levels and encodes need an encode session",
        ));
    }
    Ok(session)
}

impl CommandRecorder<'_> {
    /// Encodes `encode.src` into `encode.dst` with the bound session. The
    /// picture is intra coded: pictures and slices of other types are
    /// refused, and so are reference lists that name a picture. It is kept
    /// as a reference picture in the setup slot its codec names, if any. An
    /// active query covers one encode.
    ///
    /// # Safety
    ///
    /// The source is in its encode source layout, the bitstream range is
    /// ordered after earlier uses, and the session's parameters hold the
    /// sets the codec parameters name. The buffer and the pictures' images
    /// were made for the session's profile. The session is at the quality level
    /// its parameters were made for, which is checked only once the scope
    /// has set the level or reset the session. A setup picture is in its
    /// DPB layout and was bound, with slot index -1, when the scope began.
    ///
    /// This call and the driver follow the raw pointers in the codec
    /// parameters: the picture's `pRefLists`, and in what that points to,
    /// `pRefList0ModOperations`, `pRefList1ModOperations` and
    /// `pRefPicMarkingOperations`; and each slice header's `pWeightTable`.
    /// Each must point to values that stay alive through this call, as
    /// many as the counts beside it say, or be null where the flags and
    /// counts call for none.
    pub unsafe fn encode_video(&mut self, encode: &VideoEncode<'_>) -> Result<(), VulkanError> {
        let encode_video = encode_fns(self.device_shared())?.cmd_encode_video_khr;
        let session = self
            .video_session
            .clone()
            .ok_or(CommandError::NotActive("video coding"))?;
        let mode = self.video_encode.mode();
        check_encode(encode_session(&session)?, encode, mode)?;
        let VideoEncodeCodec::H264 { picture, .. } = encode.codec;
        // SAFETY: the caller vouches that `pRefLists` is null or points to
        // a live value.
        let reference_lists = unsafe { picture.pRefLists.as_ref() };
        check_h264_picture(picture, reference_lists)?;
        self.require_usage(
            encode.dst,
            vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR,
            "VIDEO_ENCODE_DST_KHR",
        )?;
        self.video_encode.check_quality_level()?;
        self.queries.note_coding()?;
        let VideoEncodeCodec::H264 {
            picture,
            slices,
            setup,
        } = encode.codec;
        let setup_picture = setup.map(|setup| setup.picture.raw());
        let mut setup_codec = setup.map(|setup| {
            vk::VideoEncodeH264DpbSlotInfoKHR::default().std_reference_info(setup.reference)
        });
        let setup_slot = match (setup, &setup_picture, setup_codec.as_mut()) {
            (Some(setup), Some(raw), Some(codec)) => {
                Some(raw_setup_slot(setup.slot_index, raw, codec))
            }
            _ => None,
        };
        let entries: Vec<_> = slices
            .iter()
            .map(|slice| {
                vk::VideoEncodeH264NaluSliceInfoKHR::default()
                    .constant_qp(slice.constant_qp)
                    .std_slice_header(slice.header)
            })
            .collect();
        let mut h264 = vk::VideoEncodeH264PictureInfoKHR::default()
            .nalu_slice_entries(&entries)
            .std_picture_info(picture);
        let src = encode.src.raw();
        let mut info = vk::VideoEncodeInfoKHR::default()
            .dst_buffer(encode.dst.raw())
            .dst_buffer_offset(encode.dst_offset)
            .dst_buffer_range(encode.dst_range)
            .src_picture_resource(src)
            .push_next(&mut h264);
        if let Some(setup_slot) = &setup_slot {
            info = info.setup_reference_slot(setup_slot);
        }
        // SAFETY: a scope with an encode session is active and the encode
        // checked; the caller vouches for layouts, ordering, the codec's
        // parameters with their pointers, and the setup picture's binding.
        unsafe { encode_video(self.raw(), &info) };
        self.track_buffer(encode.dst);
        self.retain(encode.src.view.clone());
        if let Some(setup) = setup {
            self.retain(setup.picture.view.clone());
        }
        Ok(())
    }
}

/// Checks an encode in rate control `mode` against its session: the
/// codec, slices, bitstream range, source extent and setup slot.
fn check_encode(
    session: &VideoSession,
    encode: &VideoEncode<'_>,
    mode: vk::VideoEncodeRateControlModeFlagsKHR,
) -> Result<(), VulkanError> {
    let VideoEncodeCodec::H264 { slices, setup, .. } = encode.codec;
    if !matches!(session.profile().codec, VideoCodec::EncodeH264 { .. }) {
        return Err(CommandError::Invalid("encodes use the session's codec").into());
    }
    let limits = &session.capabilities().encode.h264;
    check_h264_slices(slices, encode.src.coded_extent, mode, limits)?;
    session.check_bitstream(encode.dst, encode.dst_offset, encode.dst_range)?;
    session.check_coded_extent(encode.src.coded_extent)?;
    session.check_picture(PictureRole::Coded, &encode.src)?;
    session.check_setup(
        setup
            .as_ref()
            .map(|setup| (setup.slot_index, &setup.picture)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{raw_layers, raw_rate_control};
    use crate::video::{VideoRateControl, VideoRateLayer};

    fn rate_control(layers: &[VideoRateLayer]) -> VideoRateControl<'_> {
        VideoRateControl {
            mode: vk::VideoEncodeRateControlModeFlagsKHR::CBR,
            layers,
            virtual_buffer_size_ms: 1000,
            initial_virtual_buffer_size_ms: 500,
        }
    }

    #[test]
    fn no_layers_reach_the_driver_as_a_null_pointer() {
        let rate = rate_control(&[]);
        let layers = raw_layers(&rate);
        let raw = raw_rate_control(&rate, &layers);
        assert_eq!(raw.layer_count, 0);
        assert!(raw.p_layers.is_null());
    }

    #[test]
    fn layers_reach_the_driver_with_their_count() {
        let layer = [VideoRateLayer {
            average_bitrate: 1_000_000,
            max_bitrate: 1_000_000,
            frame_rate: (30, 1),
        }];
        let rate = rate_control(&layer);
        let layers = raw_layers(&rate);
        let raw = raw_rate_control(&rate, &layers);
        assert_eq!(raw.layer_count, 1);
        assert_eq!(raw.p_layers, layers.as_ptr());
    }
}
