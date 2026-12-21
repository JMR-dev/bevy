//! Vertex buffers, viewports, scissors and draws.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::recorder::{check_range, require_usage, CommandRecorder};
use super::viewport::{check_scissors, check_viewports, ViewportLimits};
use super::CommandError;
use crate::buffer::Buffer;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Binds `buffers`, each at an offset, to vertex bindings from `first`,
    /// and keeps them alive until the list's submission completes.
    pub fn bind_vertex_buffers(
        &mut self,
        first: u32,
        buffers: &[(&Arc<Buffer>, u64)],
    ) -> Result<(), VulkanError> {
        let max = self.device_shared().limits().max_vertex_input_bindings;
        let count = u32::try_from(buffers.len()).unwrap_or(u32::MAX);
        let end = first.saturating_add(count);
        if end > max {
            return Err(CommandError::OverLimit {
                what: "maxVertexInputBindings",
                value: end,
                max,
            }
            .into());
        }
        for &(buffer, offset) in buffers {
            require_usage(buffer, vk::BufferUsageFlags::VERTEX_BUFFER, "VERTEX_BUFFER")?;
            check_range(buffer, offset, 1)?;
        }
        let raw: Vec<_> = buffers.iter().map(|(buffer, _)| buffer.raw()).collect();
        let offsets: Vec<_> = buffers.iter().map(|&(_, offset)| offset).collect();
        // SAFETY: usage and offsets were checked; the buffers are tracked below.
        unsafe {
            self.device()
                .cmd_bind_vertex_buffers(self.raw(), first, &raw, &offsets);
        }
        for &(buffer, _) in buffers {
            self.track_buffer(buffer);
        }
        Ok(())
    }

    /// Sets viewports from slot `first`, checked against the device's limits.
    pub fn set_viewports(
        &mut self,
        first: u32,
        viewports: &[vk::Viewport],
    ) -> Result<(), VulkanError> {
        check_viewports(first, viewports, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the viewports were checked.
        unsafe { self.device().cmd_set_viewport(self.raw(), first, viewports) };
        Ok(())
    }

    /// Sets scissors from slot `first`, checked against the device's limits.
    pub fn set_scissors(&mut self, first: u32, scissors: &[vk::Rect2D]) -> Result<(), VulkanError> {
        check_scissors(first, scissors, &ViewportLimits::of(self.device_shared()))?;
        // SAFETY: the scissors were checked.
        unsafe { self.device().cmd_set_scissor(self.raw(), first, scissors) };
        Ok(())
    }

    /// Sets the blend constant color.
    pub fn set_blend_constants(&mut self, constants: [f32; 4]) {
        // SAFETY: any constants are valid.
        unsafe {
            self.device()
                .cmd_set_blend_constants(self.raw(), &constants);
        }
    }

    /// Sets the stencil reference for `faces`, which names at least one face.
    pub fn set_stencil_reference(
        &mut self,
        faces: vk::StencilFaceFlags,
        reference: u32,
    ) -> Result<(), VulkanError> {
        if faces.is_empty() || !vk::StencilFaceFlags::FRONT_AND_BACK.contains(faces) {
            return Err(CommandError::Invalid(
                "stencil references are set for the front face, the back face or both",
            )
            .into());
        }
        // SAFETY: the face mask was checked.
        unsafe {
            self.device()
                .cmd_set_stencil_reference(self.raw(), faces, reference);
        }
        Ok(())
    }

    /// Draws `vertex_count` vertices for each of `instance_count` instances.
    ///
    /// # Safety
    ///
    /// A graphics pipeline made for the current rendering's formats is
    /// bound, with every vertex buffer, descriptor set, push constant and
    /// dynamic state it reads, and the ranges it reads are in bounds.
    pub unsafe fn draw(
        &mut self,
        vertex_count: u32,
        instance_count: u32,
        first_vertex: u32,
        first_instance: u32,
    ) -> Result<(), VulkanError> {
        self.require_rendering()?;
        // SAFETY: inside rendering; the caller vouches for the bound state.
        unsafe {
            self.device().cmd_draw(
                self.raw(),
                vertex_count,
                instance_count,
                first_vertex,
                first_instance,
            );
        }
        Ok(())
    }

    /// Draws `index_count` indices from the bound index buffer for each of
    /// `instance_count` instances.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw`], with an index buffer bound whose range holds
    /// the indices read.
    pub unsafe fn draw_indexed(
        &mut self,
        index_count: u32,
        instance_count: u32,
        first_index: u32,
        vertex_offset: i32,
        first_instance: u32,
    ) -> Result<(), VulkanError> {
        self.require_rendering()?;
        // SAFETY: inside rendering; the caller vouches for the bound state.
        unsafe {
            self.device().cmd_draw_indexed(
                self.raw(),
                index_count,
                instance_count,
                first_index,
                vertex_offset,
                first_instance,
            );
        }
        Ok(())
    }

    fn require_rendering(&self) -> Result<(), CommandError> {
        match self.rendering {
            Some(_) => Ok(()),
            None => Err(CommandError::OutsideRendering("draws")),
        }
    }
}
