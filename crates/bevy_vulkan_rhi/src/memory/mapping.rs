//! Host access to mapped memory through copies, so no Rust reference ever
//! points at memory the GPU may also touch.

use core::ptr::NonNull;

use ash::vk;

use super::block::MemoryBlock;
use super::placement::atom_range;
use super::MemoryError;
use crate::error::{VkResultExt, VulkanError};

/// Exclusive host access to a mapped [`MemoryBlock`]. Writes are flushed and
/// reads invalidated when the memory isn't host coherent.
#[derive(Debug)]
pub struct HostMapping<'a> {
    block: &'a MemoryBlock,
    pointer: NonNull<u8>,
}

impl<'a> HostMapping<'a> {
    pub(super) fn new(block: &'a MemoryBlock, pointer: NonNull<u8>) -> Self {
        Self { block, pointer }
    }

    /// Size of the mapping in bytes.
    pub fn len(&self) -> u64 {
        self.block.size()
    }

    /// Whether the mapping is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Copies `data` to `offset`, then flushes it if the memory isn't coherent.
    pub fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), VulkanError> {
        let start = self.checked_start(offset, data.len())?;
        // SAFETY: the range is inside the mapping, this mapping is the only
        // one, and `data` can't overlap memory Rust doesn't own.
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.pointer.as_ptr().add(start),
                data.len(),
            );
        }
        if !self.is_coherent() {
            self.flush(offset, data.len() as u64)?;
        }
        Ok(())
    }

    /// Invalidates `offset` if the memory isn't coherent, then copies it into `out`.
    pub fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), VulkanError> {
        let start = self.checked_start(offset, out.len())?;
        if !self.is_coherent() {
            self.invalidate(offset, out.len() as u64)?;
        }
        // SAFETY: as in `write`.
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.pointer.as_ptr().add(start),
                out.as_mut_ptr(),
                out.len(),
            );
        }
        Ok(())
    }

    /// Makes host writes to `len` bytes at `offset` visible to the device.
    pub fn flush(&self, offset: u64, len: u64) -> Result<(), VulkanError> {
        let range = self.memory_range(offset, len)?;
        let device = &self.block.allocator().device.device;
        // SAFETY: the range lies in mapped memory and is aligned to the atom size.
        unsafe { device.flush_mapped_memory_ranges(&[range]) }.during("vkFlushMappedMemoryRanges")
    }

    /// Makes device writes to `len` bytes at `offset` visible to the host.
    pub fn invalidate(&self, offset: u64, len: u64) -> Result<(), VulkanError> {
        let range = self.memory_range(offset, len)?;
        let device = &self.block.allocator().device.device;
        // SAFETY: as in `flush`.
        unsafe { device.invalidate_mapped_memory_ranges(&[range]) }
            .during("vkInvalidateMappedMemoryRanges")
    }

    fn is_coherent(&self) -> bool {
        self.block
            .properties()
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
    }

    fn checked_start(&self, offset: u64, len: usize) -> Result<usize, VulkanError> {
        let len = len as u64;
        let size = self.len();
        if offset.checked_add(len).is_none_or(|end| end > size) {
            return Err(MemoryError::OutOfRange { offset, len, size }.into());
        }
        // The mapping is addressable memory, so its offsets fit in `usize`.
        Ok(offset as usize)
    }

    fn memory_range(
        &self,
        offset: u64,
        len: u64,
    ) -> Result<vk::MappedMemoryRange<'static>, VulkanError> {
        self.checked_start(offset, usize::try_from(len).unwrap_or(usize::MAX))?;
        let atom = self.block.allocator().non_coherent_atom;
        // gpu-allocator only hands out coherent host memory, where any range in
        // the allocation is valid; only raw memory needs the end clamped.
        let memory_size = self.block.memory_size().unwrap_or(u64::MAX);
        let (start, size) = atom_range(self.block.offset() + offset, len, atom, memory_size);
        Ok(vk::MappedMemoryRange::default()
            .memory(self.block.memory())
            .offset(start)
            .size(size))
    }
}

impl Drop for HostMapping<'_> {
    fn drop(&mut self) {
        self.block.release_mapping();
    }
}
