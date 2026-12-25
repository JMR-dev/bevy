//! Setting dynamic state from extensions: the logic op and patch control
//! points (`VK_EXT_extended_dynamic_state2`), the vertex input
//! (`VK_EXT_vertex_input_dynamic_state`) and color write enables
//! (`VK_EXT_color_write_enable`).

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;

use super::dynamic_support::check_setter;
use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;
use crate::image::all_features;
use crate::pipeline::{check_attribute_formats, check_vertex_input, GraphicsLimits, VertexInput};

impl CommandRecorder<'_> {
    /// Sets the logic op. Needs `extendedDynamicState2LogicOp` or
    /// `shaderObject`.
    pub fn set_logic_op(&mut self, op: vk::LogicOp) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_setter(Feature::EXTENDED_DYNAMIC_STATE2_LOGIC_OP)?;
        let functions = self.eds2()?;
        // SAFETY: what allows the setter is on.
        unsafe { functions.cmd_set_logic_op(self.raw(), op) };
        self.dynamic.set(S::LOGIC_OP_EXT);
        Ok(())
    }

    /// Sets how many control points make a patch, up to the device's
    /// `maxTessellationPatchSize`. Needs
    /// `extendedDynamicState2PatchControlPoints` or `shaderObject`.
    pub fn set_patch_control_points(&mut self, points: u32) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_setter(Feature::EXTENDED_DYNAMIC_STATE2_PATCH_CONTROL_POINTS)?;
        let device = self.device_shared();
        let max = device.limits().max_tessellation_patch_size;
        if points == 0 || points > max {
            return Err(CommandError::OverLimit {
                what: "maxTessellationPatchSize",
                value: points,
                max,
            }
            .into());
        }
        let functions = self.eds2()?;
        // SAFETY: what allows the setter is on and the count was checked.
        unsafe { functions.cmd_set_patch_control_points(self.raw(), points) };
        self.dynamic.set(S::PATCH_CONTROL_POINTS_EXT);
        Ok(())
    }

    /// Sets the vertex bindings and attributes, checked as a pipeline's
    /// would be. Every binding advances once per vertex or instance; step
    /// divisors aren't wrapped yet. Also sets the binding strides. Needs
    /// `vertexInputDynamicState` or `shaderObject`.
    pub fn set_vertex_input(&mut self, input: &VertexInput<'_>) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_setter(Feature::VERTEX_INPUT_DYNAMIC_STATE)?;
        let device = self.device_shared();
        check_vertex_input(input, &GraphicsLimits::of(device))?;
        check_attribute_formats(input.attributes, |format| all_features(device, format))?;
        let bindings: Vec<_> = input
            .bindings
            .iter()
            .map(|binding| {
                vk::VertexInputBindingDescription2EXT::default()
                    .binding(binding.binding)
                    .stride(binding.stride)
                    .input_rate(binding.input_rate)
                    .divisor(1)
            })
            .collect();
        let attributes: Vec<_> = input
            .attributes
            .iter()
            .map(|attribute| {
                vk::VertexInputAttributeDescription2EXT::default()
                    .location(attribute.location)
                    .binding(attribute.binding)
                    .format(attribute.format)
                    .offset(attribute.offset)
            })
            .collect();
        let functions = self
            .device_shared()
            .extension_fns
            .vertex_input_dynamic_state
            .as_ref()
            .ok_or(CommandError::FeatureNotEnabled(
                "VK_EXT_vertex_input_dynamic_state",
            ))?;
        // SAFETY: what allows the setter is on and the input was checked.
        unsafe { functions.cmd_set_vertex_input(self.raw(), &bindings, &attributes) };
        self.dynamic.set(S::VERTEX_INPUT_EXT);
        Ok(())
    }

    /// Turns writes to each color attachment on or off, one entry per
    /// attachment. Needs `colorWriteEnable`.
    pub fn set_color_write_enable(&mut self, enables: &[bool]) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        self.require_feature(Feature::COLOR_WRITE_ENABLE)?;
        let device = self.device_shared();
        let max = device.limits().max_color_attachments;
        let count = u32::try_from(enables.len()).unwrap_or(u32::MAX);
        if count == 0 || count > max {
            return Err(CommandError::OverLimit {
                what: "maxColorAttachments",
                value: count,
                max,
            }
            .into());
        }
        let raw: Vec<vk::Bool32> = enables.iter().map(|&on| vk::Bool32::from(on)).collect();
        let set = device
            .extension_fns
            .color_write_enable
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_EXT_color_write_enable"))?
            .fp()
            .cmd_set_color_write_enable_ext;
        // SAFETY: the extension and feature are on, and `raw` holds `count`
        // entries.
        unsafe { set(self.raw(), count, raw.as_ptr()) };
        self.dynamic.set(S::COLOR_WRITE_ENABLE_EXT);
        Ok(())
    }

    /// Checks `feature` is on.
    pub(super) fn require_feature(&self, feature: Feature) -> Result<(), CommandError> {
        if self.device_shared().has(feature) {
            Ok(())
        } else {
            Err(CommandError::FeatureNotEnabled(feature.name()))
        }
    }

    /// Checks the setter whose own feature is `feature` may be called.
    pub(super) fn require_setter(&self, feature: Feature) -> Result<(), CommandError> {
        let device = self.device_shared();
        check_setter(feature, |needed| device.has(needed))
    }

    fn eds2(&self) -> Result<&ash::ext::extended_dynamic_state2::Device, CommandError> {
        self.device_shared()
            .extension_fns
            .extended_dynamic_state2
            .as_ref()
            .ok_or(CommandError::FeatureNotEnabled(
                "VK_EXT_extended_dynamic_state2",
            ))
    }
}
