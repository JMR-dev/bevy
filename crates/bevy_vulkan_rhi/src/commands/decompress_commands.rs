//! NVIDIA's memory decompression (`VK_NV_memory_decompression`): the GPU
//! decodes `GDeflate` streams from one buffer region into another.

use alloc::sync::Arc;

use ash::vk;

use super::decompress_rules::{check_indirect_regions, check_regions, REGION};
use super::indirect_rules::check_args;
use super::queue_rules::SHADERS;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::device::extension_properties;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Decompresses each region, outside rendering. Order its writes and
    /// reads with [`crate::barrier::Access::General`], as the extension
    /// names no narrower stage.
    ///
    /// # Safety
    ///
    /// Each region's source holds a whole stream in its method's format,
    /// and both ranges lie in live buffers that outlast the list.
    pub unsafe fn decompress_memory(
        &mut self,
        regions: &[vk::DecompressMemoryRegionNV],
    ) -> Result<(), VulkanError> {
        let fns = self.decompression_fns()?;
        check_regions(regions, self.decompression_methods())?;
        // SAFETY: the extension is on and the regions checked; the caller
        // vouches for their contents.
        unsafe { fns.cmd_decompress_memory(self.raw(), regions) };
        Ok(())
    }

    /// Decompresses the regions listed `stride` bytes apart from `offset`
    /// in `commands`, as many as the `u32` at `count_offset` in `count`
    /// says. Both buffers are retained.
    ///
    /// # Safety
    ///
    /// The count is at most `maxDecompressionIndirectCount`, the listed
    /// regions fit `commands` and follow the rules
    /// [`Self::decompress_memory`] checks, and they meet its contract.
    pub unsafe fn decompress_memory_indirect_count(
        &mut self,
        commands: &Arc<Buffer>,
        offset: u64,
        count: &Arc<Buffer>,
        count_offset: u64,
        stride: u32,
    ) -> Result<(), VulkanError> {
        let fns = self.decompression_fns()?;
        for used in [commands, count] {
            self.require_usage(
                used,
                vk::BufferUsageFlags::INDIRECT_BUFFER,
                "INDIRECT_BUFFER",
            )?;
        }
        check_args(offset, u64::from(REGION), commands.size())?;
        check_args(count_offset, 4, count.size())?;
        let commands_address = commands.device_address()? + offset;
        let count_address = count.device_address()? + count_offset;
        check_indirect_regions(commands_address, count_address, stride)?;
        // SAFETY: the extension is on, and the addresses checked and
        // their buffers retained; the caller vouches for the regions.
        unsafe {
            fns.cmd_decompress_memory_indirect_count(
                self.raw(),
                commands_address,
                count_address,
                stride,
            );
        }
        self.track_buffer(commands);
        self.track_buffer(count);
        Ok(())
    }

    fn decompression_fns(&self) -> Result<ash::nv::memory_decompression::Device, CommandError> {
        self.require_queue(SHADERS)?;
        let missing = CommandError::NeedsExtension("VK_NV_memory_decompression");
        let fns = self
            .device_shared()
            .extension_fns
            .memory_decompression
            .clone()
            .ok_or(missing)?;
        self.require_feature(Feature::MEMORY_DECOMPRESSION)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("decompressions"));
        }
        self.outside_video_coding()?;
        Ok(fns)
    }

    fn decompression_methods(&self) -> vk::MemoryDecompressionMethodFlagsNV {
        extension_properties::<vk::PhysicalDeviceMemoryDecompressionPropertiesNV>(
            self.device_shared(),
            ash::nv::memory_decompression::NAME,
        )
        .map_or(
            vk::MemoryDecompressionMethodFlagsNV::empty(),
            |properties| properties.decompression_methods,
        )
    }
}
