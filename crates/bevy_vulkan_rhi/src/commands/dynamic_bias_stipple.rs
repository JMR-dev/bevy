//! Setting the line stipple (`VK_KHR_line_rasterization`, or its EXT
//! original) and depth bias with an explicit representation
//! (`VK_EXT_depth_bias_control`).

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::DynamicState as S;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;
use crate::instance::InstanceShared;

/// The line stipple function of whichever line rasterization extension is
/// enabled, KHR first.
pub(crate) enum LineStippleFns {
    Khr(ash::khr::line_rasterization::Device),
    Ext(ash::ext::line_rasterization::Device),
}

impl LineStippleFns {
    /// Loads the table of the enabled extension, if either is.
    pub(crate) fn load(
        instance: &InstanceShared,
        device: &ash::Device,
        enabled: &[&'static CStr],
    ) -> Option<Self> {
        let raw = &instance.instance;
        if enabled.contains(&ash::khr::line_rasterization::NAME) {
            return Some(Self::Khr(ash::khr::line_rasterization::Device::new(
                raw, device,
            )));
        }
        enabled
            .contains(&ash::ext::line_rasterization::NAME)
            .then(|| Self::Ext(ash::ext::line_rasterization::Device::new(raw, device)))
    }
}

/// A depth bias and how its constant factor is scaled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthBias2 {
    /// The constant added to each fragment's depth.
    pub constant: f32,
    /// The largest or smallest bias allowed; non-zero needs
    /// `depthBiasClamp`.
    pub clamp: f32,
    /// The factor of the fragment's slope.
    pub slope: f32,
    /// How the constant factor is scaled.
    pub representation: vk::DepthBiasRepresentationEXT,
    /// Whether the bias is applied exactly; needs `depthBiasExact`.
    pub exact: bool,
}

impl CommandRecorder<'_> {
    /// Sets the line stipple: each pattern bit repeats `factor` times, from
    /// 1 to 256. Needs a line rasterization extension.
    pub fn set_line_stipple(&mut self, factor: u32, pattern: u16) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        if !(1..=256).contains(&factor) {
            return Err(CommandError::Invalid("line stipple factors run from 1 to 256").into());
        }
        let functions = self
            .device_shared()
            .extension_fns
            .line_stipple
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_KHR_line_rasterization"))?;
        // SAFETY: the extension is on and the factor was checked.
        unsafe {
            match functions {
                LineStippleFns::Khr(khr) => khr.cmd_set_line_stipple(self.raw(), factor, pattern),
                LineStippleFns::Ext(ext) => {
                    (ext.fp().cmd_set_line_stipple_ext)(self.raw(), factor, pattern);
                }
            }
        }
        self.dynamic.set(S::LINE_STIPPLE_KHR);
        Ok(())
    }

    /// Sets the depth bias with an explicit representation. Needs
    /// `depthBiasControl`, and the feature each choice in `bias` names.
    pub fn set_depth_bias2(&mut self, bias: &DepthBias2) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_feature(Feature::DEPTH_BIAS_CONTROL)?;
        for feature in depth_bias_features(bias)? {
            self.require_feature(feature)?;
        }
        let set = self
            .device_shared()
            .extension_fns
            .depth_bias_control
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_EXT_depth_bias_control"))?
            .fp()
            .cmd_set_depth_bias2_ext;
        let mut representation = vk::DepthBiasRepresentationInfoEXT::default()
            .depth_bias_representation(bias.representation)
            .depth_bias_exact(bias.exact);
        let info = vk::DepthBiasInfoEXT::default()
            .depth_bias_constant_factor(bias.constant)
            .depth_bias_clamp(bias.clamp)
            .depth_bias_slope_factor(bias.slope)
            .push_next(&mut representation);
        // SAFETY: the extension and every feature `bias` uses are on.
        unsafe { set(self.raw(), &info) };
        self.dynamic.set(S::DEPTH_BIAS);
        Ok(())
    }
}

/// The features `bias` uses beyond `depthBiasControl`.
pub(super) fn depth_bias_features(bias: &DepthBias2) -> Result<Vec<Feature>, CommandError> {
    let representation = match bias.representation {
        vk::DepthBiasRepresentationEXT::LEAST_REPRESENTABLE_VALUE_FORMAT => None,
        vk::DepthBiasRepresentationEXT::LEAST_REPRESENTABLE_VALUE_FORCE_UNORM => {
            Some(Feature::LEAST_REPRESENTABLE_VALUE_FORCE_UNORM_REPRESENTATION)
        }
        vk::DepthBiasRepresentationEXT::FLOAT => Some(Feature::FLOAT_REPRESENTATION),
        _ => return Err(CommandError::Invalid("unknown depth bias representation")),
    };
    let clamp = (bias.clamp != 0.0).then_some(Feature::DEPTH_BIAS_CLAMP);
    let exact = bias.exact.then_some(Feature::DEPTH_BIAS_EXACT);
    Ok([representation, clamp, exact]
        .into_iter()
        .flatten()
        .collect())
}
