//! Recording commands on [`Image`]s, which the list keeps alive.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::TRANSFERS;
use super::recorder::CommandRecorder;
use super::transfer_rules::{check_buffer_regions, check_regions};
use super::CommandError;
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::image::Image;

impl CommandRecorder<'_> {
    /// Orders accesses to `range` of `image`, changing its layout as needed,
    /// and keeps the image alive until the list's submission finishes. Fails
    /// unless the range is in the image.
    ///
    /// # Safety
    /// The image's current layout must be the one `before` implies. The range
    /// names both depth and stencil when the format has both, unless
    /// `separateDepthStencilLayouts` is on.
    pub unsafe fn image_barrier_on(
        &mut self,
        image: &Arc<Image>,
        range: vk::ImageSubresourceRange,
        before: &[Access],
        after: &[Access],
        contents: Contents,
    ) -> Result<(), VulkanError> {
        self.require_own_image(image)?;
        image.check_barrier_range(range)?;
        // SAFETY: the image has the range and is retained below; the caller
        // vouches for its layout.
        unsafe { self.image_barrier(image.raw(), range, before, after, contents) }?;
        self.retain(image.clone());
        Ok(())
    }

    /// Copies `regions` of `src` into the single-sampled `dst`, which is in
    /// `layout`. Depth and stencil copy only on queues with graphics.
    ///
    /// # Safety
    /// `layout` must be `dst`'s current layout, `TRANSFER_DST_OPTIMAL` or
    /// `GENERAL`; the regions must lie on the queue family's image transfer
    /// granularity and not overlap; barriers must order the copy against
    /// other accesses.
    pub unsafe fn copy_buffer_to_image(
        &mut self,
        src: &Arc<Buffer>,
        dst: &Arc<Image>,
        layout: vk::ImageLayout,
        regions: &[vk::BufferImageCopy],
    ) -> Result<(), VulkanError> {
        self.require_transfer(TRANSFERS)?;
        self.require_usage(src, vk::BufferUsageFlags::TRANSFER_SRC, "TRANSFER_SRC")?;
        self.require_image_usage(dst, vk::ImageUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        require_one_sample(dst)?;
        check_regions(regions)?;
        check_buffer_regions(self.queue_flags(), regions)?;
        dst.check_buffer_copies(src.size(), regions, self.names_all_left())?;
        // SAFETY: usages and regions were checked; the caller vouches for the
        // rest.
        unsafe {
            self.device().cmd_copy_buffer_to_image(
                self.raw(),
                src.raw(),
                dst.raw(),
                layout,
                regions,
            );
        }
        self.track_buffer(src);
        self.retain(dst.clone());
        Ok(())
    }

    /// Copies `regions` of the single-sampled `src`, which is in `layout`,
    /// into `dst`. Depth and stencil copy only on queues with graphics.
    ///
    /// # Safety
    /// `layout` must be `src`'s current layout, `TRANSFER_SRC_OPTIMAL` or
    /// `GENERAL`; the regions must lie on the queue family's image transfer
    /// granularity and not overlap; barriers must order the copy against
    /// other accesses.
    pub unsafe fn copy_image_to_buffer(
        &mut self,
        src: &Arc<Image>,
        layout: vk::ImageLayout,
        dst: &Arc<Buffer>,
        regions: &[vk::BufferImageCopy],
    ) -> Result<(), VulkanError> {
        self.require_transfer(TRANSFERS)?;
        self.require_image_usage(src, vk::ImageUsageFlags::TRANSFER_SRC, "TRANSFER_SRC")?;
        require_one_sample(src)?;
        self.require_usage(dst, vk::BufferUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        check_regions(regions)?;
        check_buffer_regions(self.queue_flags(), regions)?;
        src.check_buffer_copies(dst.size(), regions, self.names_all_left())?;
        // SAFETY: usages and regions were checked; the caller vouches for the
        // rest.
        unsafe {
            self.device().cmd_copy_image_to_buffer(
                self.raw(),
                src.raw(),
                layout,
                dst.raw(),
                regions,
            );
        }
        self.retain(src.clone());
        self.track_buffer(dst);
        Ok(())
    }

    /// Whether regions can name all layers left with
    /// [`vk::REMAINING_ARRAY_LAYERS`].
    pub(crate) fn names_all_left(&self) -> bool {
        self.device_shared().maintenance5().is_some()
    }
}

/// Checks `image` can be copied to or from a buffer, one sample per texel.
fn require_one_sample(image: &Image) -> Result<(), CommandError> {
    if image.samples() == vk::SampleCountFlags::TYPE_1 {
        Ok(())
    } else {
        Err(CommandError::SampleCount(
            "buffers copy to and from single-sampled images",
        ))
    }
}
