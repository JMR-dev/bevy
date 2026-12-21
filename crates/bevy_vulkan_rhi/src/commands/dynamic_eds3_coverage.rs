//! Setting conservative rasterization and NVIDIA's viewport and coverage
//! state from `VK_EXT_extended_dynamic_state3`. A setter whose value is
//! an extension's enum or struct also needs that extension.

use core::ffi::CStr;

use ash::vk;
use ash::vk::DynamicState as S;

use super::recorder::CommandRecorder;
use super::CommandError;
use crate::device::extension_properties;
use crate::error::VulkanError;

/// The most samples a pixel can have, and so coverage modulation entries.
const MAX_SAMPLES: usize = 64;

impl CommandRecorder<'_> {
    /// Sets the conservative rasterization mode. Needs
    /// `VK_EXT_conservative_rasterization`.
    pub fn set_conservative_rasterization_mode(
        &mut self,
        mode: vk::ConservativeRasterizationModeEXT,
    ) -> Result<(), VulkanError> {
        self.require_extension(ash::ext::conservative_rasterization::NAME)?;
        let eds3 = self.eds3("extendedDynamicState3ConservativeRasterizationMode")?;
        // SAFETY: the extensions and feature are on.
        unsafe { eds3.cmd_set_conservative_rasterization_mode(self.raw(), mode) };
        self.dynamic.set(S::CONSERVATIVE_RASTERIZATION_MODE_EXT);
        Ok(())
    }

    /// Sets how far past the primitive overestimation reaches, from 0 to
    /// the device's `maxExtraPrimitiveOverestimationSize`.
    pub fn set_extra_primitive_overestimation_size(
        &mut self,
        size: f32,
    ) -> Result<(), VulkanError> {
        let properties =
            extension_properties::<vk::PhysicalDeviceConservativeRasterizationPropertiesEXT>(
                self.device_shared(),
                ash::ext::conservative_rasterization::NAME,
            )
            .ok_or(CommandError::NeedsExtension(
                "VK_EXT_conservative_rasterization",
            ))?;
        if !(0.0..=properties.max_extra_primitive_overestimation_size).contains(&size) {
            return Err(CommandError::Invalid(
                "the size is outside 0..=maxExtraPrimitiveOverestimationSize",
            )
            .into());
        }
        let eds3 = self.eds3("extendedDynamicState3ExtraPrimitiveOverestimationSize")?;
        // SAFETY: the extensions and feature are on; the size was checked.
        unsafe { eds3.cmd_set_extra_primitive_overestimation_size(self.raw(), size) };
        self.dynamic.set(S::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT);
        Ok(())
    }

    /// Turns viewport W scaling on or off.
    pub fn set_viewport_w_scaling_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3("extendedDynamicState3ViewportWScalingEnable")?;
        // SAFETY: the extension and feature are on.
        unsafe { eds3.cmd_set_viewport_w_scaling_enable_nv(self.raw(), enable) };
        self.dynamic.set(S::VIEWPORT_W_SCALING_ENABLE_NV);
        Ok(())
    }

    /// Sets the swizzles of viewports from `first`, within `maxViewports`.
    /// Needs `VK_NV_viewport_swizzle`.
    pub fn set_viewport_swizzle(
        &mut self,
        first: u32,
        swizzles: &[vk::ViewportSwizzleNV],
    ) -> Result<(), VulkanError> {
        self.require_extension(ash::nv::viewport_swizzle::NAME)?;
        let max = self.device_shared().limits().max_viewports;
        let end = first.saturating_add(u32::try_from(swizzles.len()).unwrap_or(u32::MAX));
        if swizzles.is_empty() || end > max {
            let what = "maxViewports";
            return Err(CommandError::OverLimit {
                what,
                value: end,
                max,
            }
            .into());
        }
        let eds3 = self.eds3("extendedDynamicState3ViewportSwizzle")?;
        // SAFETY: the extensions and feature are on; the range was checked.
        unsafe { eds3.cmd_set_viewport_swizzle_nv(self.raw(), first, swizzles) };
        self.dynamic.set(S::VIEWPORT_SWIZZLE_NV);
        Ok(())
    }

    /// Turns writing coverage to a color output on or off.
    pub fn set_coverage_to_color_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3("extendedDynamicState3CoverageToColorEnable")?;
        // SAFETY: the extension and feature are on.
        unsafe { eds3.cmd_set_coverage_to_color_enable_nv(self.raw(), enable) };
        self.dynamic.set(S::COVERAGE_TO_COLOR_ENABLE_NV);
        Ok(())
    }

    /// Sets the color output coverage is written to, below
    /// `maxColorAttachments`.
    pub fn set_coverage_to_color_location(&mut self, location: u32) -> Result<(), VulkanError> {
        let max = self.device_shared().limits().max_color_attachments;
        if location >= max {
            let what = "maxColorAttachments";
            let value = location.saturating_add(1);
            return Err(CommandError::OverLimit { what, value, max }.into());
        }
        let eds3 = self.eds3("extendedDynamicState3CoverageToColorLocation")?;
        // SAFETY: the extension and feature are on; the location was checked.
        unsafe { eds3.cmd_set_coverage_to_color_location_nv(self.raw(), location) };
        self.dynamic.set(S::COVERAGE_TO_COLOR_LOCATION_NV);
        Ok(())
    }

    /// Sets which channels coverage modulates. Needs
    /// `VK_NV_framebuffer_mixed_samples`.
    pub fn set_coverage_modulation_mode(
        &mut self,
        mode: vk::CoverageModulationModeNV,
    ) -> Result<(), VulkanError> {
        self.require_extension(ash::nv::framebuffer_mixed_samples::NAME)?;
        let eds3 = self.eds3("extendedDynamicState3CoverageModulationMode")?;
        // SAFETY: the extensions and feature are on.
        unsafe { eds3.cmd_set_coverage_modulation_mode_nv(self.raw(), mode) };
        self.dynamic.set(S::COVERAGE_MODULATION_MODE_NV);
        Ok(())
    }

    /// Turns the coverage modulation table on or off.
    pub fn set_coverage_modulation_table_enable(
        &mut self,
        enable: bool,
    ) -> Result<(), VulkanError> {
        let eds3 = self.eds3("extendedDynamicState3CoverageModulationTableEnable")?;
        // SAFETY: the extension and feature are on.
        unsafe { eds3.cmd_set_coverage_modulation_table_enable_nv(self.raw(), enable) };
        self.dynamic.set(S::COVERAGE_MODULATION_TABLE_ENABLE_NV);
        Ok(())
    }

    /// Sets the coverage modulation table: one factor per rasterization
    /// sample over color samples, so 1 to 64 entries.
    pub fn set_coverage_modulation_table(&mut self, table: &[f32]) -> Result<(), VulkanError> {
        if !(1..=MAX_SAMPLES).contains(&table.len()) {
            return Err(
                CommandError::Invalid("a coverage modulation table has 1 to 64 entries").into(),
            );
        }
        let eds3 = self.eds3("extendedDynamicState3CoverageModulationTable")?;
        // SAFETY: the extension and feature are on; the length was checked.
        unsafe { eds3.cmd_set_coverage_modulation_table_nv(self.raw(), table) };
        self.dynamic.set(S::COVERAGE_MODULATION_TABLE_NV);
        Ok(())
    }

    /// Turns the shading rate image on or off.
    pub fn set_shading_rate_image_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let eds3 = self.eds3("extendedDynamicState3ShadingRateImageEnable")?;
        // SAFETY: the extension and feature are on.
        unsafe { eds3.cmd_set_shading_rate_image_enable_nv(self.raw(), enable) };
        self.dynamic.set(S::SHADING_RATE_IMAGE_ENABLE_NV);
        Ok(())
    }

    /// Turns the representative fragment test on or off.
    pub fn set_representative_fragment_test_enable(
        &mut self,
        enable: bool,
    ) -> Result<(), VulkanError> {
        let eds3 = self.eds3("extendedDynamicState3RepresentativeFragmentTestEnable")?;
        // SAFETY: the extension and feature are on.
        unsafe { eds3.cmd_set_representative_fragment_test_enable_nv(self.raw(), enable) };
        self.dynamic.set(S::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV);
        Ok(())
    }

    /// Sets how coverage reduces to color samples. Needs
    /// `VK_NV_coverage_reduction_mode`.
    pub fn set_coverage_reduction_mode(
        &mut self,
        mode: vk::CoverageReductionModeNV,
    ) -> Result<(), VulkanError> {
        self.require_extension(ash::nv::coverage_reduction_mode::NAME)?;
        let eds3 = self.eds3("extendedDynamicState3CoverageReductionMode")?;
        // SAFETY: the extensions and feature are on.
        unsafe { eds3.cmd_set_coverage_reduction_mode_nv(self.raw(), mode) };
        self.dynamic.set(S::COVERAGE_REDUCTION_MODE_NV);
        Ok(())
    }

    fn require_extension(&self, name: &'static CStr) -> Result<(), CommandError> {
        if self.has_extension(name) {
            Ok(())
        } else {
            Err(CommandError::NeedsExtension(
                name.to_str().unwrap_or("an extension the setter needs"),
            ))
        }
    }
}
