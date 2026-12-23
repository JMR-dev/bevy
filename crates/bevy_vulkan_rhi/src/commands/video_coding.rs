//! Video coding scopes: decode and encode commands record between
//! [`CommandRecorder::begin_video_coding`] and
//! [`CommandRecorder::end_video_coding`].

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::secondary::ListKind;
use super::video_encode::{encode_session, raw_layers, raw_rate_control};
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::non_empty::non_empty;
use crate::query::QueryKind;
use crate::video::capabilities::{family_video, video_fns};
use crate::video::encode_rules::{check_control, check_rate_control};
use crate::video::encode_scope::EncodeScope;
use crate::video::picture_rules::{check_distinct, check_reference_images};
use crate::video::rules::{check_slots, SlotUse};
use crate::video::session::PictureRole;
use crate::video::{
    VideoCodingControl, VideoRateControl, VideoReferenceSlot, VideoSession, VideoSessionParameters,
};

impl CommandRecorder<'_> {
    /// Begins coding with `session` and its `parameters`, binding the
    /// pictures `slots` name to their DPB slots. Records outside
    /// rendering, with no queries active, in a primary list from the
    /// session's queue family. An encode session names the rate control
    /// it is in, or `None` for the default.
    ///
    /// # Safety
    ///
    /// The session was reset before any other use, each non-negative slot
    /// is active in it with the picture named, the pictures are in their
    /// DPB layout and their images were made for its profile, and
    /// `rate_control` is the session's current one.
    ///
    /// Until the scope ends, the list records only coding commands, video
    /// queries, timestamps, barriers, events and debug labels. Transfers,
    /// pipeline and shader binds and other queries are refused; the rest
    /// is unchecked.
    pub unsafe fn begin_video_coding(
        &mut self,
        session: &Arc<VideoSession>,
        parameters: Option<&Arc<VideoSessionParameters>>,
        slots: &[VideoReferenceSlot<'_>],
        rate_control: Option<&VideoRateControl<'_>>,
    ) -> Result<(), VulkanError> {
        let begin = video_fns(self.device_shared())?.cmd_begin_video_coding_khr;
        self.check_begin(session, parameters, slots)?;
        if let Some(rate_control) = rate_control {
            let limits = &encode_session(session)?.capabilities().encode;
            check_rate_control(rate_control, limits)?;
        }
        let pictures: Vec<_> = slots
            .iter()
            .map(|slot| slot.picture.map(|picture| picture.raw()))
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
        let layers = rate_control.map(raw_layers).unwrap_or_default();
        let mut raw_rate = rate_control.map(|rate| raw_rate_control(rate, &layers));
        let mut info = vk::VideoBeginCodingInfoKHR::default()
            .video_session(session.raw())
            .video_session_parameters(raw_parameters);
        if let Some(raw_slots) = non_empty(&raw_slots) {
            info = info.reference_slots(raw_slots);
        }
        if let Some(raw_rate) = raw_rate.as_mut() {
            info = info.push_next(raw_rate);
        }
        self.video.begin(None)?;
        self.video_session = Some(session.clone());
        let level = parameters.map_or(0, |parameters| parameters.quality_level());
        self.video_encode = EncodeScope::new(level, rate_control);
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
        if self.kind != ListKind::Primary {
            return Err(CommandError::Invalid("video coding records in primary lists").into());
        }
        self.require_own(session.device(), "the session is from another device")?;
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
        let mut places = Vec::new();
        for picture in slots.iter().filter_map(|slot| slot.picture) {
            session.check_picture(PictureRole::Reference, &picture)?;
            places.push(picture.place());
        }
        check_distinct(&places)?;
        let images: Vec<_> = places.iter().map(|place| place.image).collect();
        check_reference_images(session.capabilities().flags, &images)?;
        Ok(())
    }

    /// Controls the session in the active scope: a reset readies a new
    /// session, or one being reused, for coding, and encode sessions
    /// take a rate control and a quality level.
    ///
    /// # Safety
    ///
    /// Resetting deactivates every DPB slot: later coding doesn't refer to
    /// the pictures they held. Scopes begun later name the rate control
    /// set here.
    pub unsafe fn control_video_coding(
        &mut self,
        control: &VideoCodingControl<'_>,
    ) -> Result<(), VulkanError> {
        let fns = video_fns(self.device_shared())?;
        let session = self
            .video_session
            .clone()
            .ok_or(CommandError::NotActive("video coding"))?;
        let flags = control_flags(control);
        if flags.is_empty() {
            return Err(CommandError::Invalid("a video coding control changes something").into());
        }
        if flags != vk::VideoCodingControlFlagsKHR::RESET {
            check_control(control, &encode_session(&session)?.capabilities().encode)?;
        }
        let layers = control
            .rate_control
            .as_ref()
            .map(raw_layers)
            .unwrap_or_default();
        let mut raw_rate = control
            .rate_control
            .as_ref()
            .map(|rate| raw_rate_control(rate, &layers));
        let mut quality = vk::VideoEncodeQualityLevelInfoKHR::default()
            .quality_level(control.quality_level.unwrap_or_default());
        let mut info = vk::VideoCodingControlInfoKHR::default().flags(flags);
        if let Some(raw_rate) = raw_rate.as_mut() {
            info = info.push_next(raw_rate);
        }
        if control.quality_level.is_some() {
            info = info.push_next(&mut quality);
        }
        // SAFETY: the extension is on and a scope is active.
        unsafe { (fns.cmd_control_video_coding_khr)(self.raw(), &info) };
        self.video_encode.note_control(control);
        Ok(())
    }

    /// Ends the active video coding scope, once its queries have ended.
    pub fn end_video_coding(&mut self) -> Result<(), VulkanError> {
        let end = video_fns(self.device_shared())?.cmd_end_video_coding_khr;
        if self.video.is_active() {
            self.queries.check_finished()?;
        }
        self.video.end(None)?;
        self.video_session = None;
        let info = vk::VideoEndCodingInfoKHR::default();
        // SAFETY: the extension is on, and the scope this ends is active.
        unsafe { end(self.raw(), &info) };
        Ok(())
    }
}

/// The control flags for what `control` changes.
fn control_flags(control: &VideoCodingControl<'_>) -> vk::VideoCodingControlFlagsKHR {
    use vk::VideoCodingControlFlagsKHR as F;
    let mut flags = F::empty();
    if control.reset {
        flags |= F::RESET;
    }
    if control.rate_control.is_some() {
        flags |= F::ENCODE_RATE_CONTROL;
    }
    if control.quality_level.is_some() {
        flags |= F::ENCODE_QUALITY_LEVEL;
    }
    flags
}

impl CommandRecorder<'_> {
    /// Checks no video coding scope is active, as transfers, pipeline and
    /// shader binds, and executing secondary lists need.
    pub(super) fn outside_video_coding(&self) -> Result<(), CommandError> {
        if self.video.is_active() {
            return Err(CommandError::Invalid(
                "transfers, binds and executed lists record outside video coding",
            ));
        }
        Ok(())
    }

    /// Checks a query of `kind` may begin: video queries only in a scope
    /// coding their profile, with no other query active, result status
    /// queries only on families that report it, no query with an inline
    /// query session bound, and other queries only outside video coding.
    pub(super) fn check_video_query(&self, kind: QueryKind) -> Result<(), VulkanError> {
        if matches!(kind, QueryKind::ResultStatusOnly { .. })
            && !family_video(self.device_shared(), self.family()).result_status
        {
            return Err(CommandError::Invalid("the queue family reports result status").into());
        }
        if self
            .video_session
            .as_ref()
            .is_some_and(|s| s.inline_queries())
        {
            return Err(CommandError::Invalid(
                "queries don't begin with an inline query session bound",
            )
            .into());
        }
        match (kind.video_profile(), &self.video_session) {
            (Some(profile), Some(session)) if session.profile() == profile => {
                Ok(self.queries.check_finished()?)
            }
            (Some(_), _) => Err(CommandError::Invalid(
                "video queries begin in a scope coding their profile",
            )
            .into()),
            (None, Some(_)) => {
                Err(CommandError::Invalid("only video queries begin in video coding scopes").into())
            }
            (None, None) => Ok(()),
        }
    }
}

/// A coding operation's setup slot as Vulkan takes it: slot `index`
/// holding `picture`, with the codec's DPB slot info `codec` chained.
pub(super) fn raw_setup_slot<'a, C: vk::ExtendsVideoReferenceSlotInfoKHR + ?Sized>(
    index: u32,
    picture: &'a vk::VideoPictureResourceInfoKHR<'a>,
    codec: &'a mut C,
) -> vk::VideoReferenceSlotInfoKHR<'a> {
    // `check_setup` keeps the index below the session's DPB slot count.
    let index = i32::try_from(index).unwrap_or(i32::MAX);
    vk::VideoReferenceSlotInfoKHR::default()
        .slot_index(index)
        .picture_resource(picture)
        .push_next(codec)
}
