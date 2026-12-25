//! Setting rasterization and multisample state from
//! `VK_EXT_extended_dynamic_state3`. Each setter needs its own EDS3
//! feature or `shaderObject`, plus any feature or limit its value calls for.

use ash::ext::extended_dynamic_state3::Device as Eds3;
use ash::vk;
use ash::vk::DynamicState as S;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::capabilities::capability::{Capability, Feature};
use crate::device::{extension_properties, is_one_sample_count};
use crate::error::VulkanError;
use crate::pipeline::{polygon_mode_need, PolygonNeed};

impl CommandRecorder<'_> {
    /// Sets where tessellation's domain origin lies.
    pub fn set_tessellation_domain_origin(
        &mut self,
        origin: vk::TessellationDomainOrigin,
    ) -> Result<(), VulkanError> {
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_TESSELLATION_DOMAIN_ORIGIN)?;
        // SAFETY: what allows the setter is on.
        unsafe { eds3.cmd_set_tessellation_domain_origin(self.raw(), origin) };
        self.dynamic.set(S::TESSELLATION_DOMAIN_ORIGIN_EXT);
        Ok(())
    }

    /// Turns depth clamping on or off; on needs `depthClamp`.
    pub fn set_depth_clamp_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        if enable {
            self.require_feature(Feature::DEPTH_CLAMP)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLAMP_ENABLE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_depth_clamp_enable(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_CLAMP_ENABLE_EXT);
        Ok(())
    }

    /// Sets how polygons are drawn: lines and points need
    /// `fillModeNonSolid`, and rectangles need `VK_NV_fill_rectangle`.
    pub fn set_polygon_mode(&mut self, mode: vk::PolygonMode) -> Result<(), VulkanError> {
        let need = polygon_mode_need(mode).ok_or(CommandError::Invalid("unknown polygon mode"))?;
        match need {
            PolygonNeed::Nothing => {}
            PolygonNeed::Feature(feature) => self.require_feature(feature)?,
            PolygonNeed::Extension(name) => {
                if !self.has_extension(name) {
                    let extension = Capability::Extension(name);
                    return Err(CommandError::NeedsExtension(extension.name()).into());
                }
            }
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_POLYGON_MODE)?;
        // SAFETY: what allows the setter and mode is on.
        unsafe { eds3.cmd_set_polygon_mode(self.raw(), mode) };
        self.dynamic.set(S::POLYGON_MODE_EXT);
        Ok(())
    }

    /// Sets the rasterization sample count, one count.
    pub fn set_rasterization_samples(
        &mut self,
        samples: vk::SampleCountFlags,
    ) -> Result<(), VulkanError> {
        sample_words(samples)?;
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_RASTERIZATION_SAMPLES)?;
        // SAFETY: what allows the setter is on; one count is named.
        unsafe { eds3.cmd_set_rasterization_samples(self.raw(), samples) };
        self.dynamic.set(S::RASTERIZATION_SAMPLES_EXT);
        Ok(())
    }

    /// Sets the sample mask for `samples`, one 32-bit word per 32 samples.
    pub fn set_sample_mask(
        &mut self,
        samples: vk::SampleCountFlags,
        mask: &[vk::SampleMask],
    ) -> Result<(), VulkanError> {
        if mask.len() != sample_words(samples)? {
            return Err(CommandError::Invalid("a sample mask has one word per 32 samples").into());
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_SAMPLE_MASK)?;
        // SAFETY: what allows the setter is on; the mask is sized.
        unsafe { eds3.cmd_set_sample_mask(self.raw(), samples, mask) };
        self.dynamic.set(S::SAMPLE_MASK_EXT);
        Ok(())
    }

    /// Turns alpha to coverage on or off.
    pub fn set_alpha_to_coverage_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_ALPHA_TO_COVERAGE_ENABLE)?;
        // SAFETY: what allows the setter is on.
        unsafe { eds3.cmd_set_alpha_to_coverage_enable(self.raw(), enable) };
        self.dynamic.set(S::ALPHA_TO_COVERAGE_ENABLE_EXT);
        Ok(())
    }

    /// Turns alpha to one on or off; on needs `alphaToOne`.
    pub fn set_alpha_to_one_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        if enable {
            self.require_feature(Feature::ALPHA_TO_ONE)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_ALPHA_TO_ONE_ENABLE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_alpha_to_one_enable(self.raw(), enable) };
        self.dynamic.set(S::ALPHA_TO_ONE_ENABLE_EXT);
        Ok(())
    }

    /// Turns the logic op on or off; on needs `logicOp`.
    pub fn set_logic_op_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        if enable {
            self.require_feature(Feature::LOGIC_OP)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_LOGIC_OP_ENABLE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_logic_op_enable(self.raw(), enable) };
        self.dynamic.set(S::LOGIC_OP_ENABLE_EXT);
        Ok(())
    }

    /// Sets which vertex stream is rasterized. Needs `transformFeedback`;
    /// the stream is below `maxTransformFeedbackStreams`, and only 0 unless
    /// the device can select the rasterized stream.
    pub fn set_rasterization_stream(&mut self, stream: u32) -> Result<(), VulkanError> {
        self.require_feature(Feature::TRANSFORM_FEEDBACK)?;
        let properties = extension_properties::<vk::PhysicalDeviceTransformFeedbackPropertiesEXT>(
            self.device_shared(),
            ash::ext::transform_feedback::NAME,
        )
        .ok_or(CommandError::NeedsExtension("VK_EXT_transform_feedback"))?;
        let max = properties.max_transform_feedback_streams;
        if stream >= max {
            let what = "maxTransformFeedbackStreams";
            let value = stream.saturating_add(1);
            return Err(CommandError::OverLimit { what, value, max }.into());
        }
        if stream != 0 && properties.transform_feedback_rasterization_stream_select != vk::TRUE {
            return Err(CommandError::Invalid("the device rasterizes stream 0 only").into());
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_RASTERIZATION_STREAM)?;
        // SAFETY: what allows the setter is on; the stream was checked.
        unsafe { eds3.cmd_set_rasterization_stream(self.raw(), stream) };
        self.dynamic.set(S::RASTERIZATION_STREAM_EXT);
        Ok(())
    }

    /// Turns depth clipping on or off. Needs `depthClipEnable`.
    pub fn set_depth_clip_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        self.require_feature(Feature::DEPTH_CLIP_ENABLE)?;
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_ENABLE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_depth_clip_enable(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_CLIP_ENABLE_EXT);
        Ok(())
    }

    /// Turns custom sample locations on or off.
    pub fn set_sample_locations_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_SAMPLE_LOCATIONS_ENABLE)?;
        // SAFETY: what allows the setter is on.
        unsafe { eds3.cmd_set_sample_locations_enable(self.raw(), enable) };
        self.dynamic.set(S::SAMPLE_LOCATIONS_ENABLE_EXT);
        Ok(())
    }

    /// Sets which vertex provides flat values; the last needs
    /// `provokingVertexLast`.
    pub fn set_provoking_vertex_mode(
        &mut self,
        mode: vk::ProvokingVertexModeEXT,
    ) -> Result<(), VulkanError> {
        if mode == vk::ProvokingVertexModeEXT::LAST_VERTEX {
            self.require_feature(Feature::PROVOKING_VERTEX_LAST)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_PROVOKING_VERTEX_MODE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_provoking_vertex_mode(self.raw(), mode) };
        self.dynamic.set(S::PROVOKING_VERTEX_MODE_EXT);
        Ok(())
    }

    /// Sets how lines are rasterized, each mode but the default needing
    /// its line rasterization feature.
    pub fn set_line_rasterization_mode(
        &mut self,
        mode: vk::LineRasterizationModeEXT,
    ) -> Result<(), VulkanError> {
        if let Some(feature) = line_mode_feature(mode)? {
            self.require_feature(feature)?;
        }
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_LINE_RASTERIZATION_MODE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_line_rasterization_mode(self.raw(), mode) };
        self.dynamic.set(S::LINE_RASTERIZATION_MODE_EXT);
        Ok(())
    }

    /// Turns line stippling on or off.
    pub fn set_line_stipple_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_LINE_STIPPLE_ENABLE)?;
        // SAFETY: what allows the setter is on.
        unsafe { eds3.cmd_set_line_stipple_enable(self.raw(), enable) };
        self.dynamic.set(S::LINE_STIPPLE_ENABLE_EXT);
        Ok(())
    }

    /// Sets whether clip space depth runs from -1 rather than 0. Needs
    /// `depthClipControl`.
    pub fn set_depth_clip_negative_one_to_one(&mut self, enable: bool) -> Result<(), VulkanError> {
        self.require_feature(Feature::DEPTH_CLIP_CONTROL)?;
        let eds3 = self.eds3(Feature::EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE)?;
        // SAFETY: what allows the setter and value is on.
        unsafe { eds3.cmd_set_depth_clip_negative_one_to_one(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT);
        Ok(())
    }

    /// The EDS3 table, once the setter with the feature `feature` is
    /// checked to be allowed.
    pub(super) fn eds3(&self, feature: Feature) -> Result<&Eds3, CommandError> {
        self.require_queue(GRAPHICS)?;
        self.require_setter(feature)?;
        self.device_shared()
            .extension_fns
            .extended_dynamic_state3
            .as_ref()
            .ok_or(CommandError::NeedsExtension(
                "VK_EXT_extended_dynamic_state3",
            ))
    }

    pub(super) fn has_extension(&self, name: &core::ffi::CStr) -> bool {
        self.device_shared().enabled_extensions().contains(&name)
    }
}

/// How many 32-bit sample mask words `samples`, one count, needs.
pub(super) fn sample_words(samples: vk::SampleCountFlags) -> Result<usize, CommandError> {
    if !is_one_sample_count(samples) {
        return Err(CommandError::Invalid("name one sample count"));
    }
    Ok(samples.as_raw().div_ceil(32) as usize)
}

/// The feature a line rasterization mode needs, if any.
pub(super) fn line_mode_feature(
    mode: vk::LineRasterizationModeEXT,
) -> Result<Option<Feature>, CommandError> {
    const MODES: [(vk::LineRasterizationModeEXT, Option<Feature>); 4] = [
        (vk::LineRasterizationModeEXT::DEFAULT, None),
        (
            vk::LineRasterizationModeEXT::RECTANGULAR,
            Some(Feature::RECTANGULAR_LINES),
        ),
        (
            vk::LineRasterizationModeEXT::BRESENHAM,
            Some(Feature::BRESENHAM_LINES),
        ),
        (
            vk::LineRasterizationModeEXT::RECTANGULAR_SMOOTH,
            Some(Feature::SMOOTH_LINES),
        ),
    ];
    MODES
        .iter()
        .find(|(known, _)| *known == mode)
        .map(|(_, feature)| *feature)
        .ok_or(CommandError::Invalid("unknown line rasterization mode"))
}
