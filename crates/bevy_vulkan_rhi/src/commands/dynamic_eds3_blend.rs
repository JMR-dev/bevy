//! Setting per-attachment blend state from
//! `VK_EXT_extended_dynamic_state3`: blend enables, equations, write
//! masks and advanced blending.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;

use super::dynamic_vendor::slot_range;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::capabilities::capability::Feature;
use crate::device::extension_properties;
use crate::error::VulkanError;
use crate::pipeline::{has_blend, is_basic_blend};

const OVERLAPS: [vk::BlendOverlapEXT; 3] = [
    vk::BlendOverlapEXT::UNCORRELATED,
    vk::BlendOverlapEXT::DISJOINT,
    vk::BlendOverlapEXT::CONJOINT,
];

const DUAL_SOURCE: [vk::BlendFactor; 4] = [
    vk::BlendFactor::SRC1_COLOR,
    vk::BlendFactor::ONE_MINUS_SRC1_COLOR,
    vk::BlendFactor::SRC1_ALPHA,
    vk::BlendFactor::ONE_MINUS_SRC1_ALPHA,
];

impl CommandRecorder<'_> {
    /// Turns blending on or off for attachments from `first`.
    pub fn set_color_blend_enable(
        &mut self,
        first: u32,
        enables: &[bool],
    ) -> Result<(), VulkanError> {
        self.check_attachments(first, enables.len())?;
        let raw: Vec<vk::Bool32> = enables.iter().map(|&on| vk::Bool32::from(on)).collect();
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ENABLE)?;
        // SAFETY: what allows the setter is on; the range was checked.
        unsafe { eds3.cmd_set_color_blend_enable(self.raw(), first, &raw) };
        self.dynamic.set(S::COLOR_BLEND_ENABLE_EXT);
        Ok(())
    }

    /// Sets the blend equations of attachments from `first`. Dual-source
    /// factors need `dualSrcBlend`; advanced ops go through
    /// [`Self::set_color_blend_advanced`].
    pub fn set_color_blend_equation(
        &mut self,
        first: u32,
        equations: &[vk::ColorBlendEquationEXT],
    ) -> Result<(), VulkanError> {
        self.check_attachments(first, equations.len())?;
        if !equations
            .iter()
            .all(|e| is_basic_blend(e.color_blend_op) && is_basic_blend(e.alpha_blend_op))
        {
            return Err(
                CommandError::Invalid("advanced blend ops are set as advanced blending").into(),
            );
        }
        let factors = equations.iter().flat_map(|e| {
            [
                e.src_color_blend_factor,
                e.dst_color_blend_factor,
                e.src_alpha_blend_factor,
                e.dst_alpha_blend_factor,
            ]
        });
        if factors
            .into_iter()
            .any(|factor| DUAL_SOURCE.contains(&factor))
        {
            self.require_feature(Feature::DUAL_SRC_BLEND)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_EQUATION)?;
        // SAFETY: what allows the setter and value is on; the range and ops
        // were checked.
        unsafe { eds3.cmd_set_color_blend_equation(self.raw(), first, equations) };
        self.dynamic.set(S::COLOR_BLEND_EQUATION_EXT);
        Ok(())
    }

    /// Sets which channels attachments from `first` write.
    pub fn set_color_write_mask(
        &mut self,
        first: u32,
        masks: &[vk::ColorComponentFlags],
    ) -> Result<(), VulkanError> {
        self.check_attachments(first, masks.len())?;
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_WRITE_MASK)?;
        // SAFETY: what allows the setter is on; the range was checked.
        unsafe { eds3.cmd_set_color_write_mask(self.raw(), first, masks) };
        self.dynamic.set(S::COLOR_WRITE_MASK_EXT);
        Ok(())
    }

    /// Sets advanced blending for attachments from `first`. Needs
    /// `VK_EXT_blend_operation_advanced`, within the attachments, operations
    /// and options it supports.
    pub fn set_color_blend_advanced(
        &mut self,
        first: u32,
        advanced: &[vk::ColorBlendAdvancedEXT],
    ) -> Result<(), VulkanError> {
        self.check_attachments(first, advanced.len())?;
        let properties =
            extension_properties::<vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT>(
                self.device_shared(),
                ash::ext::blend_operation_advanced::NAME,
            )
            .ok_or(CommandError::NeedsExtension(
                "VK_EXT_blend_operation_advanced",
            ))?;
        check_advanced(first, advanced, &properties)?;
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ADVANCED)?;
        // SAFETY: what allows the setter is on; the range and options
        // were checked against the device.
        unsafe { eds3.cmd_set_color_blend_advanced(self.raw(), first, advanced) };
        self.dynamic.set(S::COLOR_BLEND_ADVANCED_EXT);
        Ok(())
    }

    /// Checks `count` attachments from `first` fit `maxColorAttachments`.
    fn check_attachments(&self, first: u32, count: usize) -> Result<(), CommandError> {
        let max = self.device_shared().limits().max_color_attachments;
        slot_range(first, count, "maxColorAttachments", max).map(|_| ())
    }
}

/// Checks advanced blending of attachments from `first` uses only what
/// the device supports.
pub(super) fn check_advanced(
    first: u32,
    advanced: &[vk::ColorBlendAdvancedEXT],
    properties: &vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT<'_>,
) -> Result<(), CommandError> {
    let max = properties.advanced_blend_max_color_attachments;
    let end = first.saturating_add(u32::try_from(advanced.len()).unwrap_or(u32::MAX));
    if end > max {
        let what = "advancedBlendMaxColorAttachments";
        return Err(CommandError::OverLimit {
            what,
            value: end,
            max,
        });
    }
    let supports = |flag: vk::Bool32| flag == vk::TRUE;
    let all_operations = supports(properties.advanced_blend_all_operations);
    for blend in advanced {
        if !has_blend(blend.advanced_blend_op, all_operations) {
            return Err(CommandError::Invalid(
                "the device doesn't have that blend operation",
            ));
        }
        if !OVERLAPS.contains(&blend.blend_overlap) {
            return Err(CommandError::Invalid("unknown blend overlap"));
        }
        let unsupported = (blend.src_premultiplied == vk::FALSE
            && !supports(properties.advanced_blend_non_premultiplied_src_color))
            || (blend.dst_premultiplied == vk::FALSE
                && !supports(properties.advanced_blend_non_premultiplied_dst_color))
            || (blend.blend_overlap != vk::BlendOverlapEXT::UNCORRELATED
                && !supports(properties.advanced_blend_correlated_overlap));
        if unsupported {
            return Err(CommandError::Invalid(
                "the device doesn't support that advanced blending option",
            ));
        }
    }
    Ok(())
}
