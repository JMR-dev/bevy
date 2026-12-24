//! Vertex buffers, viewports, scissors and draws.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::recorder::{check_range, CommandRecorder};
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
        self.check_vertex_buffers(first, buffers)?;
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

    /// Binds `buffers`, each at an offset with a stride, for pipelines
    /// whose binding strides are dynamic. Strides are at most
    /// `maxVertexInputBindingStride`.
    pub fn bind_vertex_buffers_with_strides(
        &mut self,
        first: u32,
        buffers: &[(&Arc<Buffer>, u64, u64)],
    ) -> Result<(), VulkanError> {
        let pairs: Vec<_> = buffers
            .iter()
            .map(|&(buffer, offset, _)| (buffer, offset))
            .collect();
        self.check_vertex_buffers(first, &pairs)?;
        let max = self
            .device_shared()
            .limits()
            .max_vertex_input_binding_stride;
        if let Some(&(_, _, stride)) = buffers
            .iter()
            .find(|&&(_, _, stride)| stride > u64::from(max))
        {
            return Err(CommandError::OverLimit {
                what: "maxVertexInputBindingStride",
                value: u32::try_from(stride).unwrap_or(u32::MAX),
                max,
            }
            .into());
        }
        let raw: Vec<_> = buffers.iter().map(|(buffer, _, _)| buffer.raw()).collect();
        let offsets: Vec<_> = buffers.iter().map(|&(_, offset, _)| offset).collect();
        let strides: Vec<_> = buffers.iter().map(|&(_, _, stride)| stride).collect();
        // SAFETY: usage, offsets and strides were checked; the buffers are
        // tracked below.
        unsafe {
            self.device().cmd_bind_vertex_buffers2(
                self.raw(),
                first,
                &raw,
                &offsets,
                None,
                Some(&strides),
            );
        }
        for &(buffer, _, _) in buffers {
            self.track_buffer(buffer);
        }
        self.dynamic
            .set(vk::DynamicState::VERTEX_INPUT_BINDING_STRIDE);
        Ok(())
    }

    /// Checks there is something to bind, bindings from `first` fit the
    /// device, and each buffer takes vertex reads at its offset.
    fn check_vertex_buffers(
        &self,
        first: u32,
        buffers: &[(&Arc<Buffer>, u64)],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        if buffers.is_empty() {
            return Err(CommandError::Invalid("bind at least one vertex buffer").into());
        }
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
            self.require_usage(buffer, vk::BufferUsageFlags::VERTEX_BUFFER, "VERTEX_BUFFER")?;
            check_range(buffer, offset, 1)?;
        }
        Ok(())
    }

    /// Draws `vertex_count` vertices for each of `instance_count` instances.
    ///
    /// # Safety
    ///
    /// A graphics pipeline made for the current rendering's formats is
    /// bound, with every vertex buffer, descriptor set, push constant and
    /// dynamic state it reads. The sets hold what its shaders declare, and
    /// they stay in bounds, as for [`Self::dispatch`]. So do the vertices
    /// read, unless the device has `robustBufferAccess`.
    ///
    /// The pipeline, or [`Self::set_rasterization_samples`] when it leaves
    /// that dynamic, rasterizes as many samples as each attachment has,
    /// unless an enabled feature or extension lets the counts differ.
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

    /// Checks a draw is inside rendering with every dynamic state the
    /// bound pipeline or shader objects need, and any shader objects
    /// bound to the stages a draw needs.
    pub(super) fn require_rendering(&self) -> Result<(), CommandError> {
        self.require_queue(GRAPHICS)?;
        if self.rendering.is_none() {
            return Err(CommandError::OutsideRendering("draws"));
        }
        self.check_shader_stages()?;
        self.dynamic.check_draw()
    }
}
