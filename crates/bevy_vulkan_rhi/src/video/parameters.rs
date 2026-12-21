//! Video session parameters: the codec parameter sets a session's coding
//! operations refer to.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::native::{StdVideoH264PictureParameterSet, StdVideoH264SequenceParameterSet};

use super::capabilities::video_fns;
use super::session::VideoSession;
use super::VideoCodec;
use crate::commands::CommandError;
use crate::error::{VkResultExt, VulkanError};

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
        /// The sequence parameter sets to start with.
        sps: &'a [StdVideoH264SequenceParameterSet],
        /// The picture parameter sets to start with.
        pps: &'a [StdVideoH264PictureParameterSet],
    },
}

/// Parameters for one [`VideoSession`], which they retain.
#[derive(Debug)]
pub struct VideoSessionParameters {
    raw: vk::VideoSessionParametersKHR,
    session: Arc<VideoSession>,
}

impl VideoSessionParameters {
    /// Makes parameters for `session` holding `sets`, which must be for
    /// the session's codec.
    pub fn new(
        session: &Arc<VideoSession>,
        name: &str,
        sets: &VideoParameterSets<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = session.device();
        let fns = video_fns(device)?;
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
        let info = vk::VideoSessionParametersCreateInfoKHR::default().video_session(session.raw());
        let raw = match session.profile().codec {
            VideoCodec::DecodeH264 { .. } => {
                let add = vk::VideoDecodeH264SessionParametersAddInfoKHR::default()
                    .std_sp_ss(sps)
                    .std_pp_ss(pps);
                let mut codec = vk::VideoDecodeH264SessionParametersCreateInfoKHR::default()
                    .max_std_sps_count(max_sps)
                    .max_std_pps_count(max_pps)
                    .parameters_add_info(&add);
                create(session, fns, &info.push_next(&mut codec))?
            }
            VideoCodec::EncodeH264 { .. } => {
                let add = vk::VideoEncodeH264SessionParametersAddInfoKHR::default()
                    .std_sp_ss(sps)
                    .std_pp_ss(pps);
                let mut codec = vk::VideoEncodeH264SessionParametersCreateInfoKHR::default()
                    .max_std_sps_count(max_sps)
                    .max_std_pps_count(max_pps)
                    .parameters_add_info(&add);
                create(session, fns, &info.push_next(&mut codec))?
            }
            VideoCodec::DecodeH265 { .. } | VideoCodec::EncodeH265 { .. } => {
                return Err(
                    CommandError::Invalid("parameter sets match the session's codec").into(),
                );
            }
        };
        let parameters = Arc::new(Self {
            raw,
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
}

fn create(
    session: &VideoSession,
    fns: &ash::khr::video_queue::DeviceFn,
    info: &vk::VideoSessionParametersCreateInfoKHR<'_>,
) -> Result<vk::VideoSessionParametersKHR, VulkanError> {
    let mut raw = vk::VideoSessionParametersKHR::null();
    let device = session.device().raw().handle();
    // SAFETY: the session is alive, and `info` chains the create info its
    // codec needs, with counts within their maxima.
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
