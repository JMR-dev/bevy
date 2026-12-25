//! Recording copies out of the staging ring.

use alloc::sync::Arc;

use ash::vk;

use super::StagingSlice;
use crate::buffer::Buffer;
use crate::commands::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::image::Image;

impl CommandRecorder<'_> {
    /// Copies all of `src` into `dst` at `dst_offset`, keeping the staging
    /// space in use until the list's submission finishes.
    ///
    /// # Safety
    /// Barriers must order the copy against other accesses to `dst`.
    pub unsafe fn upload_to_buffer(
        &mut self,
        src: &StagingSlice,
        dst: &Arc<Buffer>,
        dst_offset: u64,
    ) -> Result<(), VulkanError> {
        let region = vk::BufferCopy {
            src_offset: src.offset(),
            dst_offset,
            size: src.size(),
        };
        // SAFETY: the caller orders the copy; ranges are checked.
        unsafe { self.copy_buffer(src.buffer(), dst, &[region]) }?;
        self.retain(src.segment().clone());
        Ok(())
    }

    /// Copies `src` into `dst` as `region` describes, with `buffer_offset`
    /// counted from the start of `src`. The staging space stays in use until
    /// the list's submission finishes.
    ///
    /// # Safety
    /// As for [`Self::copy_buffer_to_image`].
    pub unsafe fn upload_to_image(
        &mut self,
        src: &StagingSlice,
        dst: &Arc<Image>,
        layout: vk::ImageLayout,
        region: vk::BufferImageCopy,
    ) -> Result<(), VulkanError> {
        if region.buffer_offset >= src.size() {
            return Err(CommandError::OutOfRange {
                offset: region.buffer_offset,
                size: 0,
                buffer_size: src.size(),
            }
            .into());
        }
        dst.check_buffer_copies(src.size(), &[region], self.names_all_left())?;
        let region = vk::BufferImageCopy {
            buffer_offset: src.offset() + region.buffer_offset,
            ..region
        };
        // SAFETY: the caller vouches for the layout and ordering.
        unsafe { self.copy_buffer_to_image(src.buffer(), dst, layout, &[region]) }?;
        self.retain(src.segment().clone());
        Ok(())
    }
}
