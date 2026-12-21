//! Setting the dynamic state Vulkan 1.3 made core, from extended dynamic
//! state 1 and 2. Each records which state it set, for the draw-time check.

use ash::vk;
use ash::vk::DynamicState as S;

use super::dynamic_core::check_faces;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Sets which faces are culled.
    pub fn set_cull_mode(&mut self, mode: vk::CullModeFlags) {
        // SAFETY: any mode is valid.
        unsafe { self.device().cmd_set_cull_mode(self.raw(), mode) };
        self.dynamic.set(S::CULL_MODE);
    }

    /// Sets which winding faces front.
    pub fn set_front_face(&mut self, face: vk::FrontFace) {
        // SAFETY: any face is valid.
        unsafe { self.device().cmd_set_front_face(self.raw(), face) };
        self.dynamic.set(S::FRONT_FACE);
    }

    /// Sets the primitive topology, which must be of the same class (points,
    /// lines, triangles or patches) as the pipeline's.
    pub fn set_primitive_topology(&mut self, topology: vk::PrimitiveTopology) {
        // SAFETY: the validation layer checks the class; any value is safe.
        unsafe {
            self.device()
                .cmd_set_primitive_topology(self.raw(), topology);
        }
        self.dynamic.set(S::PRIMITIVE_TOPOLOGY);
    }

    /// Turns the depth test on or off.
    pub fn set_depth_test_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe { self.device().cmd_set_depth_test_enable(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_TEST_ENABLE);
    }

    /// Turns depth writes on or off.
    pub fn set_depth_write_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe { self.device().cmd_set_depth_write_enable(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_WRITE_ENABLE);
    }

    /// Sets the depth comparison.
    pub fn set_depth_compare_op(&mut self, op: vk::CompareOp) {
        // SAFETY: plain state.
        unsafe { self.device().cmd_set_depth_compare_op(self.raw(), op) };
        self.dynamic.set(S::DEPTH_COMPARE_OP);
    }

    /// Turns the depth bounds test on or off; on needs `depthBounds`.
    pub fn set_depth_bounds_test_enable(&mut self, enable: bool) -> Result<(), VulkanError> {
        let supported = self.device_shared().enabled_features().core().depth_bounds == vk::TRUE;
        if enable && !supported {
            return Err(CommandError::FeatureNotEnabled("depthBounds").into());
        }
        // SAFETY: the feature was checked.
        unsafe {
            self.device()
                .cmd_set_depth_bounds_test_enable(self.raw(), enable);
        }
        self.dynamic.set(S::DEPTH_BOUNDS_TEST_ENABLE);
        Ok(())
    }

    /// Turns the stencil test on or off.
    pub fn set_stencil_test_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe {
            self.device()
                .cmd_set_stencil_test_enable(self.raw(), enable);
        }
        self.dynamic.set(S::STENCIL_TEST_ENABLE);
    }

    /// Sets the stencil operations for `faces`.
    pub fn set_stencil_op(
        &mut self,
        faces: vk::StencilFaceFlags,
        ops: StencilOps,
    ) -> Result<(), VulkanError> {
        check_faces(faces)?;
        // SAFETY: the face mask was checked.
        unsafe {
            self.device().cmd_set_stencil_op(
                self.raw(),
                faces,
                ops.fail,
                ops.pass,
                ops.depth_fail,
                ops.compare,
            );
        }
        self.dynamic.set(S::STENCIL_OP);
        Ok(())
    }

    /// Turns rasterizer discard on or off.
    pub fn set_rasterizer_discard_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe {
            self.device()
                .cmd_set_rasterizer_discard_enable(self.raw(), enable);
        }
        self.dynamic.set(S::RASTERIZER_DISCARD_ENABLE);
    }

    /// Turns depth bias on or off.
    pub fn set_depth_bias_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe { self.device().cmd_set_depth_bias_enable(self.raw(), enable) };
        self.dynamic.set(S::DEPTH_BIAS_ENABLE);
    }

    /// Turns primitive restart on or off.
    pub fn set_primitive_restart_enable(&mut self, enable: bool) {
        // SAFETY: plain state.
        unsafe {
            self.device()
                .cmd_set_primitive_restart_enable(self.raw(), enable);
        }
        self.dynamic.set(S::PRIMITIVE_RESTART_ENABLE);
    }
}

/// The stencil operations for one or both faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StencilOps {
    /// When the stencil test fails.
    pub fail: vk::StencilOp,
    /// When both tests pass.
    pub pass: vk::StencilOp,
    /// When the stencil test passes and the depth test fails.
    pub depth_fail: vk::StencilOp,
    /// The stencil comparison.
    pub compare: vk::CompareOp,
}
