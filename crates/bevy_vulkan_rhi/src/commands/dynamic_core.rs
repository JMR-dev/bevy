//! Setting Vulkan 1.0's dynamic state, and viewports and scissors with
//! their counts. Each setter checks what it can against the device and
//! records which state it set, for the draw-time check.

use ash::vk;
use ash::vk::DynamicState as S;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::viewport::{check_scissors, check_viewports, ViewportLimits};
use super::CommandError;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Sets viewports from slot `first`, checked against the device's limits.
    pub fn set_viewports(
        &mut self,
        first: u32,
        viewports: &[vk::Viewport],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_viewports(first, viewports, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the viewports were checked.
        unsafe { self.device().cmd_set_viewport(self.raw(), first, viewports) };
        self.dynamic.set(S::VIEWPORT);
        Ok(())
    }

    /// Sets scissors from slot `first`, checked against the device's limits.
    pub fn set_scissors(&mut self, first: u32, scissors: &[vk::Rect2D]) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_scissors(first, scissors, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the scissors were checked.
        unsafe { self.device().cmd_set_scissor(self.raw(), first, scissors) };
        self.dynamic.set(S::SCISSOR);
        Ok(())
    }

    /// Sets the viewports and their count, for pipelines whose viewport
    /// count is dynamic. A draw needs as many scissors.
    pub fn set_viewports_with_count(
        &mut self,
        viewports: &[vk::Viewport],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_viewports(0, viewports, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the viewports were checked.
        unsafe {
            self.device()
                .cmd_set_viewport_with_count(self.raw(), viewports);
        }
        self.dynamic.set_viewport_count(count(viewports.len()));
        Ok(())
    }

    /// Sets the scissors and their count, for pipelines whose scissor count
    /// is dynamic.
    pub fn set_scissors_with_count(&mut self, scissors: &[vk::Rect2D]) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_scissors(0, scissors, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the scissors were checked.
        unsafe {
            self.device()
                .cmd_set_scissor_with_count(self.raw(), scissors);
        }
        self.dynamic.set_scissor_count(count(scissors.len()));
        Ok(())
    }

    /// Sets the line width: 1.0 unless `wideLines` is on, and within the
    /// device's `lineWidthRange`.
    pub fn set_line_width(&mut self, width: f32) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let device = self.device_shared();
        let wide = device.enabled_features().core().wide_lines == vk::TRUE;
        let [min, max] = device.limits().line_width_range;
        if width != 1.0 && !wide {
            return Err(CommandError::FeatureNotEnabled("wideLines").into());
        }
        if !(min..=max).contains(&width) {
            return Err(CommandError::Invalid("the line width is outside lineWidthRange").into());
        }
        // SAFETY: the width was checked.
        unsafe { self.device().cmd_set_line_width(self.raw(), width) };
        self.dynamic.set(S::LINE_WIDTH);
        Ok(())
    }

    /// Sets the depth bias. A non-zero `clamp` needs `depthBiasClamp`.
    pub fn set_depth_bias(
        &mut self,
        constant: f32,
        clamp: f32,
        slope: f32,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let clamps = self
            .device_shared()
            .enabled_features()
            .core()
            .depth_bias_clamp
            == vk::TRUE;
        if clamp != 0.0 && !clamps {
            return Err(CommandError::FeatureNotEnabled("depthBiasClamp").into());
        }
        // SAFETY: the clamp was checked.
        unsafe {
            self.device()
                .cmd_set_depth_bias(self.raw(), constant, clamp, slope);
        }
        self.dynamic.set(S::DEPTH_BIAS);
        Ok(())
    }

    /// Sets the blend constant color.
    pub fn set_blend_constants(&mut self, constants: [f32; 4]) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        // SAFETY: any constants are valid.
        unsafe {
            self.device()
                .cmd_set_blend_constants(self.raw(), &constants);
        }
        self.dynamic.set(S::BLEND_CONSTANTS);
        Ok(())
    }

    /// Sets the depth bounds, each within 0..=1 and `min` at most `max`.
    pub fn set_depth_bounds(&mut self, min: f32, max: f32) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        if !(0.0..=1.0).contains(&min) || !(0.0..=1.0).contains(&max) {
            return Err(CommandError::Invalid("depth bounds lie within 0..=1").into());
        }
        if min > max {
            return Err(
                CommandError::Invalid("the lower depth bound is at most the upper one").into(),
            );
        }
        // SAFETY: the bounds were checked.
        unsafe { self.device().cmd_set_depth_bounds(self.raw(), min, max) };
        self.dynamic.set(S::DEPTH_BOUNDS);
        Ok(())
    }

    /// Sets the stencil compare mask for `faces`.
    pub fn set_stencil_compare_mask(
        &mut self,
        faces: vk::StencilFaceFlags,
        mask: u32,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_faces(faces)?;
        // SAFETY: the face mask was checked.
        unsafe {
            self.device()
                .cmd_set_stencil_compare_mask(self.raw(), faces, mask);
        }
        self.dynamic.set(S::STENCIL_COMPARE_MASK);
        Ok(())
    }

    /// Sets the stencil write mask for `faces`.
    pub fn set_stencil_write_mask(
        &mut self,
        faces: vk::StencilFaceFlags,
        mask: u32,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_faces(faces)?;
        // SAFETY: the face mask was checked.
        unsafe {
            self.device()
                .cmd_set_stencil_write_mask(self.raw(), faces, mask);
        }
        self.dynamic.set(S::STENCIL_WRITE_MASK);
        Ok(())
    }

    /// Sets the stencil reference for `faces`.
    pub fn set_stencil_reference(
        &mut self,
        faces: vk::StencilFaceFlags,
        reference: u32,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        check_faces(faces)?;
        // SAFETY: the face mask was checked.
        unsafe {
            self.device()
                .cmd_set_stencil_reference(self.raw(), faces, reference);
        }
        self.dynamic.set(S::STENCIL_REFERENCE);
        Ok(())
    }
}

/// Checks `faces` names the front face, the back face or both.
pub(super) fn check_faces(faces: vk::StencilFaceFlags) -> Result<(), CommandError> {
    if faces.is_empty() || !vk::StencilFaceFlags::FRONT_AND_BACK.contains(faces) {
        return Err(CommandError::Invalid(
            "stencil state is set for the front face, the back face or both",
        ));
    }
    Ok(())
}

/// A slice length as a count; the checks above refuse lengths past the
/// device's limits, far below `u32::MAX`.
fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}
