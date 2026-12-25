//! Setting discard rectangles (`VK_EXT_discard_rectangles`), viewport W
//! scalings (`VK_NV_clip_space_w_scaling`), exclusive scissors
//! (`VK_NV_scissor_exclusive`) and attachment feedback loops
//! (`VK_EXT_attachment_feedback_loop_dynamic_state`) while recording.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::viewport::{check_scissors, rect_fits, ViewportLimits};
use super::CommandError;
use crate::capabilities::capability::Feature;
use crate::device::extension_properties;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Sets discard rectangles from slot `first`, within
    /// `maxDiscardRectangles`.
    pub fn set_discard_rectangles(
        &mut self,
        first: u32,
        rectangles: &[vk::Rect2D],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let max = extension_properties::<vk::PhysicalDeviceDiscardRectanglePropertiesEXT>(
            self.device_shared(),
            ash::ext::discard_rectangles::NAME,
        )
        .ok_or(CommandError::NeedsExtension("VK_EXT_discard_rectangles"))?
        .max_discard_rectangles;
        let count = slot_range(first, rectangles.len(), "maxDiscardRectangles", max)?;
        if !rectangles.iter().all(rect_fits) {
            return Err(CommandError::Invalid(
                "discard rectangles have non-negative offsets that don't overflow",
            )
            .into());
        }
        let set = self.discard_fns()?.cmd_set_discard_rectangle_ext;
        // SAFETY: the extension is on, and `rectangles` holds `count`
        // checked entries.
        unsafe { set(self.raw(), first, count, rectangles.as_ptr()) };
        self.dynamic.set(S::DISCARD_RECTANGLE_EXT);
        Ok(())
    }

    /// Turns discard rectangles on or off. Needs version 2 of
    /// `VK_EXT_discard_rectangles`.
    pub fn set_discard_rectangle_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let set = self.discard_fns_2()?.cmd_set_discard_rectangle_enable_ext;
        // SAFETY: the extension is on, at a version with this command.
        unsafe { set(self.raw(), vk::Bool32::from(enable)) };
        self.dynamic.set(S::DISCARD_RECTANGLE_ENABLE_EXT);
        Ok(())
    }

    /// Sets whether discard rectangles keep or discard what they cover.
    /// Needs version 2 of `VK_EXT_discard_rectangles`.
    pub fn set_discard_rectangle_mode(
        &mut self,
        mode: vk::DiscardRectangleModeEXT,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let set = self.discard_fns_2()?.cmd_set_discard_rectangle_mode_ext;
        // SAFETY: the extension is on, at a version with this command.
        unsafe { set(self.raw(), mode) };
        self.dynamic.set(S::DISCARD_RECTANGLE_MODE_EXT);
        Ok(())
    }

    /// Sets the W scalings of viewports from `first`, within
    /// `maxViewports`.
    pub fn set_viewport_w_scalings(
        &mut self,
        first: u32,
        scalings: &[vk::ViewportWScalingNV],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let max = self.device_shared().limits().max_viewports;
        let count = slot_range(first, scalings.len(), "maxViewports", max)?;
        let set = self
            .device_shared()
            .extension_fns
            .clip_space_w_scaling
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_NV_clip_space_w_scaling"))?
            .fp()
            .cmd_set_viewport_w_scaling_nv;
        // SAFETY: the extension is on, and `scalings` holds `count` entries.
        unsafe { set(self.raw(), first, count, scalings.as_ptr()) };
        self.dynamic.set(S::VIEWPORT_W_SCALING_NV);
        Ok(())
    }

    /// Sets exclusive scissors from slot `first`. Needs `exclusiveScissor`.
    pub fn set_exclusive_scissors(
        &mut self,
        first: u32,
        scissors: &[vk::Rect2D],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_scissors(first, scissors, &ViewportLimits::of(self.device_shared()))?;
        let set = self.exclusive_fns()?.cmd_set_exclusive_scissor_nv;
        let count = u32::try_from(scissors.len()).unwrap_or(u32::MAX);
        // SAFETY: the feature is on, and `scissors` holds `count` checked
        // entries.
        unsafe { set(self.raw(), first, count, scissors.as_ptr()) };
        self.dynamic.set(S::EXCLUSIVE_SCISSOR_NV);
        Ok(())
    }

    /// Turns exclusive scissors from slot `first` on or off. Needs
    /// `exclusiveScissor`, at version 2 of `VK_NV_scissor_exclusive`.
    pub fn set_exclusive_scissor_enables(
        &mut self,
        first: u32,
        enables: &[bool],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let max = self.device_shared().limits().max_viewports;
        let count = slot_range(first, enables.len(), "maxViewports", max)?;
        let raw: Vec<vk::Bool32> = enables.iter().map(|&on| vk::Bool32::from(on)).collect();
        let set = self.exclusive_fns()?.cmd_set_exclusive_scissor_enable_nv;
        let version = self
            .device_shared()
            .extension_version(ash::nv::scissor_exclusive::NAME);
        check_version_2(version, "version 2 of VK_NV_scissor_exclusive")?;
        // SAFETY: the feature is on, at a version with this command, and
        // `raw` holds `count` entries.
        unsafe { set(self.raw(), first, count, raw.as_ptr()) };
        self.dynamic.set(S::EXCLUSIVE_SCISSOR_ENABLE_NV);
        Ok(())
    }

    /// Sets which aspects of the attachments form a feedback loop. Needs
    /// `attachmentFeedbackLoopDynamicState`, and any aspect needs
    /// `attachmentFeedbackLoopLayout`.
    pub fn set_attachment_feedback_loop_enable(
        &mut self,
        aspects: vk::ImageAspectFlags,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let allowed = vk::ImageAspectFlags::COLOR
            | vk::ImageAspectFlags::DEPTH
            | vk::ImageAspectFlags::STENCIL;
        if !allowed.contains(aspects) {
            return Err(CommandError::Invalid("feedback loops are color, depth or stencil").into());
        }
        self.require_feature(Feature::ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE)?;
        if !aspects.is_empty() {
            self.require_feature(Feature::ATTACHMENT_FEEDBACK_LOOP_LAYOUT)?;
        }
        let set = self
            .device_shared()
            .extension_fns
            .attachment_feedback_loop_dynamic_state
            .as_ref()
            .ok_or(CommandError::NeedsExtension(
                "VK_EXT_attachment_feedback_loop_dynamic_state",
            ))?
            .fp()
            .cmd_set_attachment_feedback_loop_enable_ext;
        // SAFETY: the extension and features are on; the aspects were
        // checked.
        unsafe { set(self.raw(), aspects) };
        self.dynamic.set(S::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT);
        Ok(())
    }

    fn discard_fns(&self) -> Result<&ash::ext::discard_rectangles::DeviceFn, CommandError> {
        self.device_shared()
            .extension_fns
            .discard_rectangles
            .as_ref()
            .map(ash::ext::discard_rectangles::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_EXT_discard_rectangles"))
    }

    /// As [`Self::discard_fns`], for the commands version 2 added.
    fn discard_fns_2(&self) -> Result<&ash::ext::discard_rectangles::DeviceFn, CommandError> {
        let version = self
            .device_shared()
            .extension_version(ash::ext::discard_rectangles::NAME);
        let fns = self.discard_fns()?;
        check_version_2(version, "version 2 of VK_EXT_discard_rectangles")?;
        Ok(fns)
    }

    fn exclusive_fns(&self) -> Result<&ash::nv::scissor_exclusive::DeviceFn, CommandError> {
        self.require_feature(Feature::EXCLUSIVE_SCISSOR)?;
        self.device_shared()
            .extension_fns
            .scissor_exclusive
            .as_ref()
            .map(ash::nv::scissor_exclusive::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_NV_scissor_exclusive"))
    }
}

/// Checks the driver's `version` of an extension has the commands its
/// version 2 added, which `needed` names. Calling one of them on an older
/// driver would abort the process.
pub(super) fn check_version_2(version: u32, needed: &'static str) -> Result<(), CommandError> {
    if version < 2 {
        return Err(CommandError::NeedsExtension(needed));
    }
    Ok(())
}

/// `len` slots from `first` as a count, checked to be at least one and to
/// end within `max`.
pub(super) fn slot_range(
    first: u32,
    len: usize,
    what: &'static str,
    max: u32,
) -> Result<u32, CommandError> {
    let count = u32::try_from(len).unwrap_or(u32::MAX);
    let end = first.saturating_add(count);
    if count == 0 || end > max {
        return Err(CommandError::OverLimit {
            what,
            value: end,
            max,
        });
    }
    Ok(count)
}
