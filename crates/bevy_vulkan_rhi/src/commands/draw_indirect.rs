//! Draws and dispatches whose arguments the GPU reads from buffers.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::{
    check_args, check_counted, check_draws, IndirectDraws, IndirectRules, DISPATCH, DRAW,
    DRAW_INDEXED,
};
use super::queue_rules::COMPUTE;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Draws `draws.count` times with `VkDrawIndirectCommand`s read from
    /// `buffer`. Several draws need `multiDrawIndirect`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw`], with the commands written, and ordered
    /// before the draw as [`crate::barrier::Access::IndirectBuffer`], and
    /// the vertices they name in bounds.
    pub unsafe fn draw_indirect(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
    ) -> Result<(), VulkanError> {
        self.check_indirect_draws(buffer, draws, DRAW)?;
        // SAFETY: inside rendering, with the arguments' layout checked; the
        // caller vouches for their contents and the bound state.
        unsafe {
            self.device().cmd_draw_indirect(
                self.raw(),
                buffer.raw(),
                draws.offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        Ok(())
    }

    /// Draws `draws.count` times with `VkDrawIndexedIndirectCommand`s read
    /// from `buffer`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_indirect`], with an index buffer bound whose
    /// range holds the indices read.
    pub unsafe fn draw_indexed_indirect(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
    ) -> Result<(), VulkanError> {
        self.check_indirect_draws(buffer, draws, DRAW_INDEXED)?;
        // SAFETY: as for `draw_indirect`.
        unsafe {
            self.device().cmd_draw_indexed_indirect(
                self.raw(),
                buffer.raw(),
                draws.offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        Ok(())
    }

    /// Draws as many times as the `u32` at `count_offset` in `count_buffer`
    /// says, at most `draws.count`, with `VkDrawIndirectCommand`s read
    /// from `buffer`. Needs `drawIndirectCount`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_indirect`], with the count written and ordered
    /// the same way, and at most `maxDrawIndirectCount`.
    pub unsafe fn draw_indirect_count(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
        count_buffer: &Arc<Buffer>,
        count_offset: u64,
    ) -> Result<(), VulkanError> {
        self.check_counted_draws(buffer, draws, (count_buffer, count_offset), DRAW)?;
        // SAFETY: as for `draw_indirect`, with the count's place checked.
        unsafe {
            self.device().cmd_draw_indirect_count(
                self.raw(),
                buffer.raw(),
                draws.offset,
                count_buffer.raw(),
                count_offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        self.track_buffer(count_buffer);
        Ok(())
    }

    /// The indexed form of [`Self::draw_indirect_count`].
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_indirect_count`], with an index buffer bound
    /// whose range holds the indices read.
    pub unsafe fn draw_indexed_indirect_count(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
        count_buffer: &Arc<Buffer>,
        count_offset: u64,
    ) -> Result<(), VulkanError> {
        self.check_counted_draws(buffer, draws, (count_buffer, count_offset), DRAW_INDEXED)?;
        // SAFETY: as for `draw_indirect_count`.
        unsafe {
            self.device().cmd_draw_indexed_indirect_count(
                self.raw(),
                buffer.raw(),
                draws.offset,
                count_buffer.raw(),
                count_offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        self.track_buffer(count_buffer);
        Ok(())
    }

    /// Dispatches the bound compute work with the
    /// `VkDispatchIndirectCommand` at `offset` in `buffer`.
    ///
    /// # Safety
    ///
    /// As for [`Self::dispatch`], with the command written, ordered before
    /// the dispatch as [`crate::barrier::Access::IndirectBuffer`], and
    /// within `maxComputeWorkGroupCount`.
    pub unsafe fn dispatch_indirect(
        &mut self,
        buffer: &Arc<Buffer>,
        offset: u64,
    ) -> Result<(), VulkanError> {
        self.require_queue(COMPUTE)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("dispatches").into());
        }
        self.require_usage(
            buffer,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
            "INDIRECT_BUFFER",
        )?;
        check_args(offset, u64::from(DISPATCH), buffer.size())?;
        // SAFETY: outside rendering, with the argument's place checked; the
        // caller vouches for its contents and the bound state.
        unsafe {
            self.device()
                .cmd_dispatch_indirect(self.raw(), buffer.raw(), offset);
        }
        self.track_buffer(buffer);
        Ok(())
    }

    fn check_indirect_draws(
        &self,
        buffer: &Buffer,
        draws: IndirectDraws,
        command_size: u32,
    ) -> Result<(), VulkanError> {
        self.require_rendering()?;
        self.check_indirect_args(buffer, draws, command_size)
    }

    /// Checks `buffer` holds `draws` of `command_size` bytes each, within
    /// the device's draw count rules.
    pub(super) fn check_indirect_args(
        &self,
        buffer: &Buffer,
        draws: IndirectDraws,
        command_size: u32,
    ) -> Result<(), VulkanError> {
        self.require_usage(
            buffer,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
            "INDIRECT_BUFFER",
        )?;
        let device = self.device_shared();
        let rules = IndirectRules {
            max_draw_count: device.limits().max_draw_indirect_count,
            multi_draw_indirect: device.has(Feature::MULTI_DRAW_INDIRECT),
        };
        check_draws(draws, command_size, buffer.size(), rules)?;
        Ok(())
    }

    fn check_counted_draws(
        &self,
        buffer: &Buffer,
        draws: IndirectDraws,
        (count_buffer, count_offset): (&Buffer, u64),
        command_size: u32,
    ) -> Result<(), VulkanError> {
        self.require_rendering()?;
        self.check_counted_args(buffer, draws, (count_buffer, count_offset), command_size)
    }

    /// Checks `buffer` holds up to `draws` of `command_size` bytes each,
    /// and the count buffer holds their count at its offset.
    pub(super) fn check_counted_args(
        &self,
        buffer: &Buffer,
        draws: IndirectDraws,
        (count_buffer, count_offset): (&Buffer, u64),
        command_size: u32,
    ) -> Result<(), VulkanError> {
        self.require_feature(Feature::DRAW_INDIRECT_COUNT)?;
        for used in [buffer, count_buffer] {
            self.require_usage(
                used,
                vk::BufferUsageFlags::INDIRECT_BUFFER,
                "INDIRECT_BUFFER",
            )?;
        }
        check_args(count_offset, 4, count_buffer.size())?;
        check_counted(draws, command_size, buffer.size())?;
        Ok(())
    }
}
