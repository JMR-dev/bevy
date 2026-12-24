//! Video session parameters: the codec parameter sets a session's coding
//! operations refer to.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::native::{StdVideoH264PictureParameterSet, StdVideoH264SequenceParameterSet};

use super::capabilities::{encode_fns, video_fns};
use super::encode_rules::check_parameters_level;
use super::h264_set_ids::H264SetIds;
use super::session::VideoSession;
use super::VideoCodec;
use crate::commands::CommandError;
use crate::error::{VkResultExt, VulkanError};
use crate::non_empty::non_empty;

/// The parameter sets a session's parameters start with, and room for
/// more.
#[derive(Clone, Copy, Debug)]
pub enum VideoParameterSets<'a> {
    /// H.264 sequence and picture parameter sets.
    H264 {
        /// How many sequence parameter sets the parameters may hold.
        max_sps: u32,
        /// How many picture parameter sets the parameters may hold.
        max_pps: u32,
        /// The sequence parameter sets to start with, each with an ID of
        /// its own.
        sps: &'a [StdVideoH264SequenceParameterSet],
        /// The picture parameter sets to start with, each with an ID its
        /// sequence parameter set has no other of.
        pps: &'a [StdVideoH264PictureParameterSet],
    },
}

/// Parameters for one [`VideoSession`], which they retain.
#[derive(Debug)]
pub struct VideoSessionParameters {
    raw: vk::VideoSessionParametersKHR,
    quality_level: u32,
    h264_ids: H264SetIds,
    session: Arc<VideoSession>,
}

impl VideoSessionParameters {
    /// Makes parameters for `session` holding `sets`, which must be for
    /// the session's codec. Encodes with them run at `quality_level`,
    /// which the session is set to by
    /// [`crate::commands::CommandRecorder::control_video_coding`]; `None`
    /// is level 0, and the only choice for decode sessions.
    ///
    /// # Safety
    ///
    /// The driver follows the raw pointers in `sets`: each sequence
    /// parameter set's `pOffsetForRefFrame`, `pScalingLists` and
    /// `pSequenceParameterSetVui`, that last one's `pHrdParameters`, and
    /// each picture parameter set's `pScalingLists`. Each must point to
    /// values that stay alive through this call, as many as the set's
    /// counts say, or be null where the set's flags and counts call for
    /// none.
    pub unsafe fn new(
        session: &Arc<VideoSession>,
        name: &str,
        sets: &VideoParameterSets<'_>,
        quality_level: Option<u32>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = session.device();
        let fns = video_fns(device)?;
        let decodes = session.profile().codec.is_decode();
        check_parameters_level(decodes, quality_level, &session.capabilities().encode)?;
        let VideoParameterSets::H264 {
            max_sps,
            max_pps,
            sps,
            pps,
        } = *sets;
        let counts = [
            ("maxStdSPSCount", sps.len(), max_sps),
            ("maxStdPPSCount", pps.len(), max_pps),
        ];
        for (what, len, max) in counts {
            let value = u32::try_from(len).unwrap_or(u32::MAX);
            if value > max {
                return Err(CommandError::OverLimit { what, value, max }.into());
            }
        }
        let h264_ids = H264SetIds::new(sps, pps);
        h264_ids.check_unique()?;
        let mut quality = vk::VideoEncodeQualityLevelInfoKHR::default()
            .quality_level(quality_level.unwrap_or_default());
        let mut info =
            vk::VideoSessionParametersCreateInfoKHR::default().video_session(session.raw());
        if quality_level.is_some() {
            info = info.push_next(&mut quality);
        }
        let raw = match session.profile().codec {
            VideoCodec::DecodeH264 { .. } => {
                let add = decode_h264_sets(sps, pps);
                let mut codec = vk::VideoDecodeH264SessionParametersCreateInfoKHR::default()
                    .max_std_sps_count(max_sps)
                    .max_std_pps_count(max_pps)
                    .parameters_add_info(&add);
                // SAFETY: the caller vouches for the sets' pointers.
                unsafe { create(session, fns, &info.push_next(&mut codec)) }?
            }
            VideoCodec::EncodeH264 { .. } => {
                let add = encode_h264_sets(sps, pps);
                let mut codec = vk::VideoEncodeH264SessionParametersCreateInfoKHR::default()
                    .max_std_sps_count(max_sps)
                    .max_std_pps_count(max_pps)
                    .parameters_add_info(&add);
                // SAFETY: the caller vouches for the sets' pointers.
                unsafe { create(session, fns, &info.push_next(&mut codec)) }?
            }
            VideoCodec::DecodeH265 { .. } | VideoCodec::EncodeH265 { .. } => {
                return Err(
                    CommandError::Invalid("parameter sets match the session's codec").into(),
                );
            }
        };
        let parameters = Arc::new(Self {
            raw,
            quality_level: quality_level.unwrap_or_default(),
            h264_ids,
            session: session.clone(),
        });
        // SAFETY: the parameters were just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(parameters)
    }

    /// The `VkVideoSessionParametersKHR`.
    pub fn raw(&self) -> vk::VideoSessionParametersKHR {
        self.raw
    }

    /// The session they are for.
    pub fn session(&self) -> &Arc<VideoSession> {
        &self.session
    }

    /// The quality level encodes with them run at.
    pub(crate) fn quality_level(&self) -> u32 {
        self.quality_level
    }

    /// The H.264 sequence parameter set `sps_id` and picture parameter set
    /// `pps_id`, as the encoder writes them into bitstreams: NAL units with
    /// start codes. Leave out either with `None`, not both. The
    /// parameters must hold each set named. A PPS named alone is found
    /// by its ID, so only one SPS may have a PPS with that ID.
    pub fn encoded_h264(
        &self,
        sps_id: Option<u8>,
        pps_id: Option<u8>,
    ) -> Result<Vec<u8>, VulkanError> {
        let get = encode_fns(self.session.device())?.get_encoded_video_session_parameters_khr;
        if !matches!(self.session.profile().codec, VideoCodec::EncodeH264 { .. }) {
            return Err(
                CommandError::Invalid("H.264 sets come from H.264 encode parameters").into(),
            );
        }
        let owner = self.h264_ids.sps_of(sps_id, pps_id)?;
        let mut h264 = vk::VideoEncodeH264SessionParametersGetInfoKHR::default()
            .write_std_sps(sps_id.is_some())
            .write_std_pps(pps_id.is_some())
            .std_sps_id(owner.into())
            .std_pps_id(pps_id.unwrap_or_default().into());
        let info = vk::VideoEncodeSessionParametersGetInfoKHR::default()
            .video_session_parameters(self.raw)
            .push_next(&mut h264);
        let device = self.session.device().raw().handle();
        let no_feedback = core::ptr::null_mut();
        let mut size = 0;
        // SAFETY: the parameters are alive and encode H.264; a null data
        // pointer asks only for the size.
        unsafe { get(device, &info, no_feedback, &mut size, core::ptr::null_mut()) }
            .result()
            .during("vkGetEncodedVideoSessionParametersKHR")?;
        let mut bytes = alloc::vec![0_u8; size];
        // SAFETY: as above, with `bytes` holding the `size` bytes asked for.
        unsafe {
            get(
                device,
                &info,
                no_feedback,
                &mut size,
                bytes.as_mut_ptr().cast(),
            )
        }
        .result()
        .during("vkGetEncodedVideoSessionParametersKHR")?;
        bytes.truncate(size);
        Ok(bytes)
    }
}

/// The H.264 sets decode parameters start with; either list may be empty.
fn decode_h264_sets<'a>(
    sps: &'a [StdVideoH264SequenceParameterSet],
    pps: &'a [StdVideoH264PictureParameterSet],
) -> vk::VideoDecodeH264SessionParametersAddInfoKHR<'a> {
    let mut add = vk::VideoDecodeH264SessionParametersAddInfoKHR::default();
    if let Some(sps) = non_empty(sps) {
        add = add.std_sp_ss(sps);
    }
    if let Some(pps) = non_empty(pps) {
        add = add.std_pp_ss(pps);
    }
    add
}

/// The H.264 sets encode parameters start with; either list may be empty.
fn encode_h264_sets<'a>(
    sps: &'a [StdVideoH264SequenceParameterSet],
    pps: &'a [StdVideoH264PictureParameterSet],
) -> vk::VideoEncodeH264SessionParametersAddInfoKHR<'a> {
    let mut add = vk::VideoEncodeH264SessionParametersAddInfoKHR::default();
    if let Some(sps) = non_empty(sps) {
        add = add.std_sp_ss(sps);
    }
    if let Some(pps) = non_empty(pps) {
        add = add.std_pp_ss(pps);
    }
    add
}

/// Makes the raw parameters.
///
/// # Safety
///
/// As for [`VideoSessionParameters::new`], for the sets `info` chains.
unsafe fn create(
    session: &VideoSession,
    fns: &ash::khr::video_queue::DeviceFn,
    info: &vk::VideoSessionParametersCreateInfoKHR<'_>,
) -> Result<vk::VideoSessionParametersKHR, VulkanError> {
    let mut raw = vk::VideoSessionParametersKHR::null();
    let device = session.device().raw().handle();
    // SAFETY: the session is alive, and `info` chains the create info its
    // codec needs, with counts within their maxima; the caller vouches for
    // the pointers in its sets.
    unsafe { (fns.create_video_session_parameters_khr)(device, info, core::ptr::null(), &mut raw) }
        .result()
        .during("vkCreateVideoSessionParametersKHR")?;
    Ok(raw)
}

impl Drop for VideoSessionParameters {
    fn drop(&mut self) {
        let device = self.session.device();
        if let Ok(fns) = video_fns(device) {
            // SAFETY: the last `Arc` is gone, and command lists retain the
            // parameters they use, so nothing does.
            unsafe {
                (fns.destroy_video_session_parameters_khr)(
                    device.raw().handle(),
                    self.raw,
                    core::ptr::null(),
                );
            }
        }
    }
}
