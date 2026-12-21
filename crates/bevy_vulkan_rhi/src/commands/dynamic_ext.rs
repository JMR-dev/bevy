//! Setting dynamic state from extensions: the logic op and patch control
//! points (`VK_EXT_extended_dynamic_state2`), the vertex input
//! (`VK_EXT_vertex_input_dynamic_state`) and color write enables
//! (`VK_EXT_color_write_enable`).

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;

use super::recorder::CommandRecorder;
use super::CommandError;
use crate::error::VulkanError;
use crate::pipeline::{check_vertex_input, dynamic_features, GraphicsLimits, VertexInput};

impl CommandRecorder<'_> {
    /// Sets the logic op. Needs `extendedDynamicState2LogicOp`.
    pub fn set_logic_op(&mut self, op: vk::LogicOp) -> Result<(), VulkanError> {
        if !dynamic_features(self.device_shared().enabled_features()).logic_op {
            return Err(CommandError::FeatureNotEnabled("extendedDynamicState2LogicOp").into());
        }
        let functions = self.eds2()?;
        // SAFETY: the extension and feature are on.
        unsafe { functions.cmd_set_logic_op(self.raw(), op) };
        self.dynamic.set(S::LOGIC_OP_EXT);
        Ok(())
    }

    /// Sets how many control points make a patch, up to the device's
    /// `maxTessellationPatchSize`. Needs
    /// `extendedDynamicState2PatchControlPoints`.
    pub fn set_patch_control_points(&mut self, points: u32) -> Result<(), VulkanError> {
        let device = self.device_shared();
        if !dynamic_features(device.enabled_features()).patch_control_points {
            return Err(
                CommandError::FeatureNotEnabled("extendedDynamicState2PatchControlPoints").into(),
            );
        }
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
        // SAFETY: the extension and feature are on and the count was checked.
        unsafe { functions.cmd_set_patch_control_points(self.raw(), points) };
        self.dynamic.set(S::PATCH_CONTROL_POINTS_EXT);
        Ok(())
    }

    /// Sets the vertex bindings and attributes, checked as a pipeline's
    /// would be. Every binding advances once per vertex or instance; step
    /// divisors aren't wrapped yet. Also sets the binding strides.
    pub fn set_vertex_input(&mut self, input: &VertexInput<'_>) -> Result<(), VulkanError> {
        let device = self.device_shared();
        if !dynamic_features(device.enabled_features()).vertex_input {
            return Err(CommandError::FeatureNotEnabled("vertexInputDynamicState").into());
        }
        check_vertex_input(input, &GraphicsLimits::of(device))?;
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
        // SAFETY: the extension and feature are on and the input was checked.
        unsafe { functions.cmd_set_vertex_input(self.raw(), &bindings, &attributes) };
        self.dynamic.set(S::VERTEX_INPUT_EXT);
        Ok(())
    }

    /// Turns writes to each color attachment on or off, one entry per
    /// attachment. Needs `colorWriteEnable`.
    pub fn set_color_write_enable(&mut self, enables: &[bool]) -> Result<(), VulkanError> {
        let device = self.device_shared();
        if !dynamic_features(device.enabled_features()).color_write {
            return Err(CommandError::FeatureNotEnabled("colorWriteEnable").into());
        }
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
            .ok_or(CommandError::FeatureNotEnabled("VK_EXT_color_write_enable"))?
            .fp()
            .cmd_set_color_write_enable_ext;
        // SAFETY: the extension and feature are on, and `raw` holds `count`
        // entries.
        unsafe { set(self.raw(), count, raw.as_ptr()) };
        self.dynamic.set(S::COLOR_WRITE_ENABLE_EXT);
        Ok(())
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
