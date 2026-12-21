//! Video coding scopes: decode and encode commands record between
//! [`CommandRecorder::begin_video_coding`] and
//! [`CommandRecorder::end_video_coding`].

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::video::capabilities::video_fns;
use crate::video::rules::{check_slots, SlotUse};
use crate::video::{VideoReferenceSlot, VideoSession, VideoSessionParameters};

impl CommandRecorder<'_> {
    /// Begins coding with `session` and its `parameters`, binding the
    /// pictures `slots` name to their DPB slots. Records outside
    /// rendering, with no queries active, in a list from the session's
    /// queue family.
    ///
    /// # Safety
    ///
    /// The session was reset before any other use, each non-negative slot
    /// is active in it with the picture named, and the pictures are in
    /// their DPB layout.
    pub unsafe fn begin_video_coding(
        &mut self,
        session: &Arc<VideoSession>,
        parameters: Option<&Arc<VideoSessionParameters>>,
        slots: &[VideoReferenceSlot<'_>],
    ) -> Result<(), VulkanError> {
        let begin = video_fns(self.device_shared())?.cmd_begin_video_coding_khr;
        self.check_begin(session, parameters, slots)?;
        let pictures: Vec<_> = slots
            .iter()
            .map(|slot| {
                slot.picture.map(|picture| {
                    vk::VideoPictureResourceInfoKHR::default()
                        .coded_offset(picture.coded_offset)
                        .coded_extent(picture.coded_extent)
                        .base_array_layer(picture.base_array_layer)
                        .image_view_binding(picture.view.raw())
                })
            })
            .collect();
        let raw_slots: Vec<_> = slots
            .iter()
            .zip(&pictures)
            .map(|(slot, picture)| {
                let info = vk::VideoReferenceSlotInfoKHR::default().slot_index(slot.slot_index);
                match picture {
                    Some(picture) => info.picture_resource(picture),
                    None => info,
                }
            })
            .collect();
        let raw_parameters = parameters.map_or(vk::VideoSessionParametersKHR::null(), |p| p.raw());
        let info = vk::VideoBeginCodingInfoKHR::default()
            .video_session(session.raw())
            .video_session_parameters(raw_parameters)
            .reference_slots(&raw_slots);
        self.video.begin(None)?;
        // SAFETY: the extension is on and the scope checked; the caller
        // vouches for the slots' state and the pictures' layouts.
        unsafe { begin(self.raw(), &info) };
        self.retain(session.clone());
        if let Some(parameters) = parameters {
            self.retain(parameters.clone());
        }
        for picture in slots.iter().filter_map(|slot| slot.picture) {
            self.retain(picture.view.clone());
        }
        Ok(())
    }

    fn check_begin(
        &self,
        session: &VideoSession,
        parameters: Option<&Arc<VideoSessionParameters>>,
        slots: &[VideoReferenceSlot<'_>],
    ) -> Result<(), VulkanError> {
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("video coding scopes").into());
        }
        self.queries.check_finished()?;
        if self.family() != session.family() {
            return Err(CommandError::Invalid(
                "video coding records on the session's queue family",
            )
            .into());
        }
        let ours = parameters.is_some_and(|p| core::ptr::eq(&**p.session(), session));
        if !ours {
            return Err(
                CommandError::Invalid("video coding uses parameters made for its session").into(),
            );
        }
        let uses: Vec<_> = slots
            .iter()
            .map(|slot| SlotUse {
                index: slot.slot_index,
                coded: slot.picture.map(|picture| picture.coded_extent),
            })
            .collect();
        let (min, max) = session.coded_extents();
        check_slots(&uses, session.max_dpb_slots(), min, max)?;
        Ok(())
    }

    /// Controls the session in the active scope; `RESET` readies a new
    /// session, or one being reused, for coding. Rate control and quality
    /// levels come with encoding.
    ///
    /// # Safety
    ///
    /// Resetting deactivates every DPB slot: later coding doesn't refer to
    /// the pictures they held.
    pub unsafe fn control_video_coding(
        &mut self,
        flags: vk::VideoCodingControlFlagsKHR,
    ) -> Result<(), VulkanError> {
        let fns = video_fns(self.device_shared())?;
        if !self.video.is_active() {
            return Err(CommandError::NotActive("video coding").into());
        }
        if flags != vk::VideoCodingControlFlagsKHR::RESET {
            return Err(CommandError::Invalid("video coding control resets the session").into());
        }
        let info = vk::VideoCodingControlInfoKHR::default().flags(flags);
        // SAFETY: the extension is on and a scope is active.
        unsafe { (fns.cmd_control_video_coding_khr)(self.raw(), &info) };
        Ok(())
    }

    /// Ends the active video coding scope.
    pub fn end_video_coding(&mut self) -> Result<(), VulkanError> {
        let end = video_fns(self.device_shared())?.cmd_end_video_coding_khr;
        self.video.end(None)?;
        let info = vk::VideoEndCodingInfoKHR::default();
        // SAFETY: the extension is on, and the scope this ends is active.
        unsafe { end(self.raw(), &info) };
        Ok(())
    }
}
