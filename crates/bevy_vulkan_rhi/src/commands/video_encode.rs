//! Video encoding: encoding pictures in a coding scope, the rate control
//! that scopes begin with and controls change, and the queries encoding
//! scopes allow.

use alloc::vec::Vec;

use ash::vk;

use super::recorder::require_usage;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::non_empty::non_empty;
use crate::query::QueryKind;
use crate::video::capabilities::encode_fns;
use crate::video::rules::{check_bitstream, Bitstream};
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
    /// Encodes `encode.src` into `encode.dst` with the bound session.
    /// The picture is intra only: it neither refers to DPB pictures nor
    /// becomes one.
    ///
    /// # Safety
    ///
    /// The source is in its encode source layout, the bitstream range is
    /// ordered after earlier uses, the session's parameters hold the sets
    /// the codec parameters name, and each slice's QP suits the session's
    /// rate control mode: in range when disabled, 0 otherwise.
    pub unsafe fn encode_video(&mut self, encode: &VideoEncode<'_>) -> Result<(), VulkanError> {
        let fns = encode_fns(self.device_shared())?;
        let session = self
            .video_session
            .clone()
            .ok_or(CommandError::NotActive("video coding"))?;
        check_encode(encode_session(&session)?, encode)?;
        let VideoEncodeCodec::H264 { picture, slices } = encode.codec;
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
        let src = vk::VideoPictureResourceInfoKHR::default()
            .coded_offset(encode.src.coded_offset)
            .coded_extent(encode.src.coded_extent)
            .base_array_layer(encode.src.base_array_layer)
            .image_view_binding(encode.src.view.raw());
        let info = vk::VideoEncodeInfoKHR::default()
            .dst_buffer(encode.dst.raw())
            .dst_buffer_offset(encode.dst_offset)
            .dst_buffer_range(encode.dst_range)
            .src_picture_resource(src)
            .push_next(&mut h264);
        // SAFETY: a scope with an encode session is active and the encode
        // checked; the caller vouches for layouts, ordering and QPs.
        unsafe { (fns.cmd_encode_video_khr)(self.raw(), &info) };
        self.retain(encode.dst.clone());
        self.retain(encode.src.view.clone());
        Ok(())
    }

    /// Checks a query of `kind` may begin: encode feedback queries only
    /// in a scope coding their profile, with no other query active, and
    /// other queries only outside video coding.
    pub(super) fn check_video_query(&self, kind: QueryKind) -> Result<(), VulkanError> {
        match (kind, &self.video_session) {
            (QueryKind::VideoEncodeFeedback { profile, .. }, Some(session))
                if session.profile() == profile =>
            {
                Ok(self.queries.check_finished()?)
            }
            (QueryKind::VideoEncodeFeedback { .. }, _) => Err(CommandError::Invalid(
                "encode feedback queries begin in a scope coding their profile",
            )
            .into()),
            (_, Some(_)) => {
                Err(CommandError::Invalid("only video queries begin in video coding scopes").into())
            }
            (_, None) => Ok(()),
        }
    }
}

/// Checks an encode against its session: the codec, slices, bitstream
/// range and source extent.
fn check_encode(session: &VideoSession, encode: &VideoEncode<'_>) -> Result<(), VulkanError> {
    let VideoEncodeCodec::H264 { slices, .. } = encode.codec;
    if !matches!(session.profile().codec, VideoCodec::EncodeH264 { .. }) {
        return Err(CommandError::Invalid("encodes use the session's codec").into());
    }
    if slices.is_empty() {
        return Err(CommandError::Invalid("a picture has at least one slice").into());
    }
    require_usage(
        encode.dst,
        vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR,
        "VIDEO_ENCODE_DST_KHR",
    )?;
    let caps = session.capabilities();
    check_bitstream(&Bitstream {
        offset: encode.dst_offset,
        range: encode.dst_range,
        buffer_size: encode.dst.size(),
        offset_alignment: caps.min_bitstream_buffer_offset_alignment,
        size_alignment: caps.min_bitstream_buffer_size_alignment,
    })?;
    let (min, max) = session.coded_extents();
    let extent = encode.src.coded_extent;
    let fits = (min.width..=max.width).contains(&extent.width)
        && (min.height..=max.height).contains(&extent.height);
    if !fits {
        return Err(
            CommandError::Invalid("source pictures are within the session's extents").into(),
        );
    }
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
