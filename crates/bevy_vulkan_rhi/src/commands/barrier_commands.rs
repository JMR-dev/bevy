//! Recording barriers, whose masks [`crate::barrier`] derives.

use alloc::sync::Arc;

use ash::vk;

use super::barrier_rules::{
    barrier_flags, check_not_empty, BarrierPlace, BarrierScope, LocalReads,
};
use super::queue_rules::BARRIERS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::barrier::{image_masks, memory_masks, Access, BarrierMasks, Contents};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;

/// The features that let shaders read attachments as tile images.
const TILE_IMAGE_READS: [Feature; 3] = [
    Feature::SHADER_TILE_IMAGE_COLOR_READ_ACCESS,
    Feature::SHADER_TILE_IMAGE_DEPTH_READ_ACCESS,
    Feature::SHADER_TILE_IMAGE_STENCIL_READ_ACCESS,
];

impl CommandRecorder<'_> {
    /// Orders all memory accesses in `before` against those in `after`.
    ///
    /// Inside dynamic rendering this needs `dynamicRenderingLocalRead`, or
    /// tile image reads for attachment accesses, and orders only fragment
    /// shaders and attachments, each region of the framebuffer by itself.
    /// Render passes refuse barriers.
    pub fn memory_barrier(
        &mut self,
        before: &[Access],
        after: &[Access],
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        let Some(masks) = memory_masks(before, after).map_err(CommandError::from)? else {
            return Ok(());
        };
        let flags = self.dependency_flags(BarrierScope::Memory, &masks)?;
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.src_stage))
            .src_access_mask(masks.src_access)
            .dst_stage_mask(masks.dst_stage)
            .dst_access_mask(masks.dst_access)];
        let dependency = vk::DependencyInfo::default()
            .dependency_flags(flags)
            .memory_barriers(&barrier);
        // SAFETY: a barrier only orders work, and this one may be recorded
        // here.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw(), &dependency) };
        Ok(())
    }

    /// Orders accesses to all of `buffer` in `before` against those in
    /// `after`. Inside rendering, the rules are [`Self::memory_barrier`]'s,
    /// though tile image reads aren't enough.
    pub fn buffer_barrier(
        &mut self,
        buffer: &Arc<Buffer>,
        before: &[Access],
        after: &[Access],
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        self.require_own_buffer(buffer)?;
        let Some(masks) = memory_masks(before, after).map_err(CommandError::from)? else {
            return Ok(());
        };
        let flags = self.dependency_flags(BarrierScope::Buffer, &masks)?;
        let barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.src_stage))
            .src_access_mask(masks.src_access)
            .dst_stage_mask(masks.dst_stage)
            .dst_access_mask(masks.dst_access)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(buffer.raw())
            .size(vk::WHOLE_SIZE)];
        let dependency = vk::DependencyInfo::default()
            .dependency_flags(flags)
            .buffer_memory_barriers(&barrier);
        // SAFETY: the barrier may be recorded here, and the buffer is
        // retained below, so it outlives the list.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw(), &dependency) };
        self.track_buffer(buffer);
        Ok(())
    }

    /// Orders accesses to `range` of `image`, changing its layout as needed.
    /// The first barrier on a swapchain's image after its acquire has
    /// [`Access::Acquired`] as `before`, even when the contents are
    /// discarded. Inside rendering, the rules are [`Self::buffer_barrier`]'s,
    /// the layout can't change, and accesses to attachments are ordered with
    /// [`Self::memory_barrier`] instead.
    ///
    /// # Safety
    /// `image` must belong to this device and outlive the list's submission,
    /// and its current layout must be the one `before` implies. If it's an
    /// attachment of the rendering in progress, that layout must be
    /// `GENERAL`. The image must have `range`'s levels and layers, and its
    /// format `range`'s aspects: both depth and stencil when it has both,
    /// unless `separateDepthStencilLayouts` is on.
    pub unsafe fn image_barrier(
        &mut self,
        image: vk::Image,
        range: vk::ImageSubresourceRange,
        before: &[Access],
        after: &[Access],
        contents: Contents,
    ) -> Result<(), VulkanError> {
        self.require_queue(BARRIERS)?;
        check_not_empty(range)?;
        let Some(masks) = image_masks(before, after, contents).map_err(CommandError::from)? else {
            return Ok(());
        };
        let scope = BarrierScope::Image {
            changes_layout: masks.old_layout != masks.new_layout,
        };
        let flags = self.dependency_flags(scope, &masks.masks)?;
        let barrier = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(self.source_stage(masks.masks.src_stage))
            .src_access_mask(masks.masks.src_access)
            .dst_stage_mask(masks.masks.dst_stage)
            .dst_access_mask(masks.masks.dst_access)
            .old_layout(masks.old_layout)
            .new_layout(masks.new_layout)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range)];
        let dependency = vk::DependencyInfo::default()
            .dependency_flags(flags)
            .image_memory_barriers(&barrier);
        // SAFETY: the barrier may be recorded here; the caller vouches for
        // the image, its range and its layout.
        unsafe { self.device().cmd_pipeline_barrier2(self.raw(), &dependency) };
        Ok(())
    }

    /// The flags for a barrier of `masks` recorded now, or why it can't be.
    fn dependency_flags(
        &self,
        scope: BarrierScope,
        masks: &BarrierMasks,
    ) -> Result<vk::DependencyFlags, CommandError> {
        self.require_masks(masks)?;
        barrier_flags(self.barrier_place(), scope, masks)
    }

    /// Where a barrier recorded now would be.
    fn barrier_place(&self) -> BarrierPlace {
        if self.rendering.is_none() {
            return BarrierPlace::OutsideRendering;
        }
        if self.subpass.is_some() {
            return BarrierPlace::RenderPass;
        }
        BarrierPlace::DynamicRendering {
            views: self.rendered_views(),
            reads: self.local_reads(),
        }
    }

    fn local_reads(&self) -> LocalReads {
        let features = self.device_shared().enabled_features();
        if features.has(Feature::DYNAMIC_RENDERING_LOCAL_READ) {
            LocalReads::On
        } else if TILE_IMAGE_READS.iter().any(|read| features.has(*read)) {
            LocalReads::TileImages
        } else {
            LocalReads::Off
        }
    }
}
