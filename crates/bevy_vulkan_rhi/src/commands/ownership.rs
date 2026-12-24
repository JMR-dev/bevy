//! Moving buffers and images between queue families. The source queue
//! records a release and the destination an acquire; between queues of one
//! family the release is an ordinary barrier and the acquire records nothing.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::BARRIERS;
use super::recorder::CommandRecorder;
use super::timeline::QueueTimeline;
use super::CommandError;
use crate::barrier::{
    image_ownership_masks, ownership_masks, Access, BarrierMasks, Contents, ImageMasks,
};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::image::Image;

/// One move of a resource from one queue to another. The release and the
/// acquire must use the same value. Between families, neither side may be a
/// host access: order those with a barrier on the family that owns the
/// resource, before the release or after the acquire.
#[derive(Clone, Copy, Debug)]
pub struct QueueTransfer<'a> {
    /// The family giving the resource up.
    pub src_family: u32,
    /// The family taking it.
    pub dst_family: u32,
    /// How the source queue last used it.
    pub before: &'a [Access],
    /// How the destination queue will use it.
    pub after: &'a [Access],
    /// Whether an image keeps its contents across the move.
    pub contents: Contents,
}

impl<'a> QueueTransfer<'a> {
    /// A move from `src`'s queue to `dst`'s, keeping contents.
    pub fn new(
        src: &QueueTimeline,
        dst: &QueueTimeline,
        before: &'a [Access],
        after: &'a [Access],
    ) -> Self {
        Self {
            src_family: src.queue().slot().family,
            dst_family: dst.queue().slot().family,
            before,
            after,
            contents: Contents::Keep,
        }
    }

    fn same_family(&self) -> bool {
        self.src_family == self.dst_family
    }
}

/// Which half of a transfer a barrier is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    Release,
    Acquire,
}

impl CommandRecorder<'_> {
    /// Gives `buffer` up to the transfer's destination family.
    ///
    /// # Safety
    /// The destination must record the matching acquire and wait for this
    /// list's submission with a semaphore.
    pub unsafe fn release_buffer(
        &mut self,
        buffer: &Arc<Buffer>,
        transfer: &QueueTransfer<'_>,
    ) -> Result<(), VulkanError> {
        self.require_own_buffer(buffer)?;
        self.check_family(transfer, Half::Release)?;
        if transfer.same_family() {
            return self.buffer_barrier(buffer, transfer.before, transfer.after);
        }
        self.buffer_half(buffer, transfer, Half::Release)
    }

    /// Takes `buffer` from the transfer's source family.
    ///
    /// # Safety
    /// The source must have recorded the matching release, and this list's
    /// submission must wait for it with a semaphore.
    pub unsafe fn acquire_buffer(
        &mut self,
        buffer: &Arc<Buffer>,
        transfer: &QueueTransfer<'_>,
    ) -> Result<(), VulkanError> {
        self.require_own_buffer(buffer)?;
        self.check_family(transfer, Half::Acquire)?;
        if transfer.same_family() {
            self.track_buffer(buffer);
            return Ok(());
        }
        self.buffer_half(buffer, transfer, Half::Acquire)
    }

    /// Gives `range` of `image` up to the transfer's destination family,
    /// changing its layout as the transfer's accesses imply. Fails unless the
    /// range is in the image.
    ///
    /// # Safety
    /// As for [`Self::release_buffer`], and the image's layout must be the one
    /// `before` implies. The range names both depth and stencil when the
    /// format has both, unless `separateDepthStencilLayouts` is on.
    pub unsafe fn release_image(
        &mut self,
        image: &Arc<Image>,
        range: vk::ImageSubresourceRange,
        transfer: &QueueTransfer<'_>,
    ) -> Result<(), VulkanError> {
        self.require_own_image(image)?;
        image.check_barrier_range(range)?;
        self.check_family(transfer, Half::Release)?;
        if transfer.same_family() {
            // SAFETY: the caller vouches for the layout.
            return unsafe {
                self.image_barrier_on(
                    image,
                    range,
                    transfer.before,
                    transfer.after,
                    transfer.contents,
                )
            };
        }
        self.image_half(image, range, transfer, Half::Release)
    }

    /// Takes `range` of `image` from the transfer's source family. Fails
    /// unless the range is in the image.
    ///
    /// # Safety
    /// As for [`Self::acquire_buffer`], with the same range as the release.
    pub unsafe fn acquire_image(
        &mut self,
        image: &Arc<Image>,
        range: vk::ImageSubresourceRange,
        transfer: &QueueTransfer<'_>,
    ) -> Result<(), VulkanError> {
        self.require_own_image(image)?;
        image.check_barrier_range(range)?;
        self.check_family(transfer, Half::Acquire)?;
        if transfer.same_family() {
            self.retain(image.clone());
            return Ok(());
        }
        self.image_half(image, range, transfer, Half::Acquire)
    }

    fn check_family(&self, transfer: &QueueTransfer<'_>, half: Half) -> Result<(), CommandError> {
        let expected = match half {
            Half::Release => transfer.src_family,
            Half::Acquire => transfer.dst_family,
        };
        if self.family() == expected {
            Ok(())
        } else {
            Err(CommandError::WrongQueueFamily)
        }
    }

    /// The fields of `half`'s barrier, for a transfer with `whole`'s masks and
    /// layouts, or why it can't be recorded now.
    fn half_barrier(&self, whole: &ImageMasks, half: Half) -> Result<ImageMasks, CommandError> {
        self.require_queue(BARRIERS)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("ownership transfers"));
        }
        // Each half leaves the other's stages out, so check both here.
        let stages = whole.masks.src_stage | whole.masks.dst_stage;
        if stages.contains(vk::PipelineStageFlags2::HOST) {
            return Err(CommandError::Invalid(
                "host accesses are ordered by barriers on the family that owns the resource",
            ));
        }
        let masks = match half {
            Half::Release => BarrierMasks {
                src_stage: self.source_stage(whole.masks.src_stage),
                dst_stage: vk::PipelineStageFlags2::NONE,
                dst_access: vk::AccessFlags2::NONE,
                ..whole.masks
            },
            Half::Acquire => BarrierMasks {
                src_stage: vk::PipelineStageFlags2::NONE,
                src_access: vk::AccessFlags2::NONE,
                ..whole.masks
            },
        };
        self.require_masks(&masks)?;
        Ok(ImageMasks { masks, ..*whole })
    }

    fn buffer_half(
        &mut self,
        buffer: &Arc<Buffer>,
        transfer: &QueueTransfer<'_>,
        half: Half,
    ) -> Result<(), VulkanError> {
        let masks = ownership_masks(transfer.before, transfer.after, transfer.contents)
            .map_err(CommandError::from)?;
        let fields = self.half_barrier(&masks, half)?;
        let barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(fields.masks.src_stage)
            .src_access_mask(fields.masks.src_access)
            .dst_stage_mask(fields.masks.dst_stage)
            .dst_access_mask(fields.masks.dst_access)
            .src_queue_family_index(transfer.src_family)
            .dst_queue_family_index(transfer.dst_family)
            .buffer(buffer.raw())
            .size(vk::WHOLE_SIZE)];
        let dependency = vk::DependencyInfo::default().buffer_memory_barriers(&barrier);
        // SAFETY: the buffer is retained below; the caller pairs the halves.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw(), &dependency) };
        self.track_buffer(buffer);
        Ok(())
    }

    fn image_half(
        &mut self,
        image: &Arc<Image>,
        range: vk::ImageSubresourceRange,
        transfer: &QueueTransfer<'_>,
        half: Half,
    ) -> Result<(), VulkanError> {
        let masks = image_ownership_masks(transfer.before, transfer.after, transfer.contents)
            .map_err(CommandError::from)?;
        let fields = self.half_barrier(&masks, half)?;
        let barrier = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(fields.masks.src_stage)
            .src_access_mask(fields.masks.src_access)
            .dst_stage_mask(fields.masks.dst_stage)
            .dst_access_mask(fields.masks.dst_access)
            .old_layout(fields.old_layout)
            .new_layout(fields.new_layout)
            .src_queue_family_index(transfer.src_family)
            .dst_queue_family_index(transfer.dst_family)
            .image(image.raw())
            .subresource_range(range)];
        let dependency = vk::DependencyInfo::default().image_memory_barriers(&barrier);
        // SAFETY: the image has the range and is retained below; the caller
        // pairs the halves and vouches for the layout.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw(), &dependency) };
        self.retain(image.clone());
        Ok(())
    }
}
