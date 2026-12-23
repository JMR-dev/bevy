//! Image clears, copies, blits and resolves. Each checks usages, formats and
//! sample counts that can be checked cheaply, and retains the images.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::{GRAPHICS, SHADERS, TRANSFERS};
use super::recorder::CommandRecorder;
use super::transfer_rules::{check_image_regions, check_regions};
use super::CommandError;
use crate::error::VulkanError;
use crate::image::format::format_features;
use crate::image::{check_blit, check_copy, check_resolve, Image};

impl CommandRecorder<'_> {
    /// Clears `ranges` of a color image in `layout` to `color`. Fails
    /// unless the image has the ranges and an uncompressed color format.
    ///
    /// # Safety
    /// `layout` must be current and `TRANSFER_DST_OPTIMAL` or `GENERAL`, and
    /// barriers must order the clear against other accesses.
    pub unsafe fn clear_color_image(
        &mut self,
        image: &Arc<Image>,
        layout: vk::ImageLayout,
        color: vk::ClearColorValue,
        ranges: &[vk::ImageSubresourceRange],
    ) -> Result<(), VulkanError> {
        self.require_transfer(SHADERS)?;
        self.require_image_usage(image, vk::ImageUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        check_regions(ranges)?;
        image.check_color_clear(ranges)?;
        // SAFETY: usage, format and ranges checked; the caller vouches for
        // layout and ordering.
        unsafe {
            self.device()
                .cmd_clear_color_image(self.raw(), image.raw(), layout, &color, ranges);
        }
        self.retain(image.clone());
        Ok(())
    }

    /// Clears `ranges` of a depth/stencil image in `layout` to `value`.
    /// Fails unless the image has the ranges.
    ///
    /// # Safety
    /// As for [`Self::clear_color_image`], and `value`'s depth must be from
    /// 0 to 1 unless `VK_EXT_depth_range_unrestricted` is on.
    pub unsafe fn clear_depth_stencil_image(
        &mut self,
        image: &Arc<Image>,
        layout: vk::ImageLayout,
        value: vk::ClearDepthStencilValue,
        ranges: &[vk::ImageSubresourceRange],
    ) -> Result<(), VulkanError> {
        self.require_transfer(GRAPHICS)?;
        self.require_image_usage(image, vk::ImageUsageFlags::TRANSFER_DST, "TRANSFER_DST")?;
        check_regions(ranges)?;
        image.check_depth_clear(ranges)?;
        // SAFETY: usage, format and ranges checked; the caller vouches for
        // layout, value and ordering.
        unsafe {
            self.device().cmd_clear_depth_stencil_image(
                self.raw(),
                image.raw(),
                layout,
                &value,
                ranges,
            );
        }
        self.retain(image.clone());
        Ok(())
    }

    /// Clears regions of the current rendering's attachments.
    ///
    /// # Safety
    /// Must be recorded inside dynamic rendering, on a queue family that
    /// supports graphics, with attachments and rectangles inside the render
    /// area.
    pub unsafe fn clear_attachments(
        &mut self,
        attachments: &[vk::ClearAttachment],
        rects: &[vk::ClearRect],
    ) {
        // SAFETY: the caller vouches for the rendering scope.
        unsafe {
            self.device()
                .cmd_clear_attachments(self.raw(), attachments, rects);
        }
    }

    /// Copies `regions` from `src` to `dst`, which have the same sample
    /// count and formats whose texels or blocks are of one size. Depth and
    /// stencil copy only between images of one format and, on queues
    /// without graphics, only single-sampled.
    ///
    /// # Safety
    /// Layouts must be current and valid for transfers; regions must lie in
    /// both images, on whole blocks of compressed formats and on the queue
    /// family's image transfer granularity, and not overlap; barriers must
    /// order the copy. Each region's `p_next` must be null or a valid chain
    /// of what Vulkan lets the region have.
    pub unsafe fn copy_image(
        &mut self,
        src: &Arc<Image>,
        src_layout: vk::ImageLayout,
        dst: &Arc<Image>,
        dst_layout: vk::ImageLayout,
        regions: &[vk::ImageCopy2<'_>],
    ) -> Result<(), VulkanError> {
        self.require_transfer(TRANSFERS)?;
        self.require_transfer_pair(src, dst)?;
        if src.samples() != dst.samples() {
            return Err(
                CommandError::SampleCount("copies need the same count in both images").into(),
            );
        }
        check_regions(regions)?;
        check_image_regions(self.queue_flags(), src.samples(), regions)?;
        check_copy(src.format(), dst.format(), regions)?;
        let info = vk::CopyImageInfo2::default()
            .src_image(src.raw())
            .src_image_layout(src_layout)
            .dst_image(dst.raw())
            .dst_image_layout(dst_layout)
            .regions(regions);
        // SAFETY: usages, sample counts and formats checked; the caller
        // vouches for the rest.
        unsafe { self.device().cmd_copy_image2(self.raw(), &info) };
        self.retain_pair(src, dst);
        Ok(())
    }

    /// Scales and converts `regions` from `src` to `dst`, both
    /// single-sampled, with `filter`. Integers blit only to integers as
    /// signed as they are, and depth and stencil only to the same format.
    ///
    /// # Safety
    /// As for [`Self::copy_image`], and both sides of a region must name
    /// the same aspects. A cubic `filter` needs `VK_EXT_filter_cubic` and a
    /// 2D `src` whose format can be filtered with it.
    pub unsafe fn blit_image(
        &mut self,
        src: &Arc<Image>,
        src_layout: vk::ImageLayout,
        dst: &Arc<Image>,
        dst_layout: vk::ImageLayout,
        regions: &[vk::ImageBlit2<'_>],
        filter: vk::Filter,
    ) -> Result<(), VulkanError> {
        self.require_transfer(GRAPHICS)?;
        self.require_transfer_pair(src, dst)?;
        let one = vk::SampleCountFlags::TYPE_1;
        if src.samples() != one || dst.samples() != one {
            return Err(CommandError::SampleCount("blits take single-sampled images").into());
        }
        check_blit(src.format(), dst.format(), filter)?;
        let linear = filter == vk::Filter::LINEAR;
        self.require_format_feature(src, vk::FormatFeatureFlags2::BLIT_SRC, "BLIT_SRC")?;
        self.require_format_feature(dst, vk::FormatFeatureFlags2::BLIT_DST, "BLIT_DST")?;
        if linear {
            let feature = vk::FormatFeatureFlags2::SAMPLED_IMAGE_FILTER_LINEAR;
            self.require_format_feature(src, feature, "SAMPLED_IMAGE_FILTER_LINEAR")?;
        }
        check_regions(regions)?;
        let info = vk::BlitImageInfo2::default()
            .src_image(src.raw())
            .src_image_layout(src_layout)
            .dst_image(dst.raw())
            .dst_image_layout(dst_layout)
            .regions(regions)
            .filter(filter);
        // SAFETY: usages, sample counts and format features checked; the
        // caller vouches for the rest.
        unsafe { self.device().cmd_blit_image2(self.raw(), &info) };
        self.retain_pair(src, dst);
        Ok(())
    }

    /// Resolves the multisampled `src` into the single-sampled `dst`, both
    /// of one color format that can be rendered to.
    ///
    /// # Safety
    /// As for [`Self::copy_image`], and regions must name the color aspect.
    pub unsafe fn resolve_image(
        &mut self,
        src: &Arc<Image>,
        src_layout: vk::ImageLayout,
        dst: &Arc<Image>,
        dst_layout: vk::ImageLayout,
        regions: &[vk::ImageResolve2<'_>],
    ) -> Result<(), VulkanError> {
        self.require_transfer(GRAPHICS)?;
        if src.samples() == vk::SampleCountFlags::TYPE_1 {
            return Err(CommandError::SampleCount("resolve sources must be multisampled").into());
        }
        if dst.samples() != vk::SampleCountFlags::TYPE_1 {
            return Err(CommandError::SampleCount("resolve targets must be single-sampled").into());
        }
        self.require_transfer_pair(src, dst)?;
        check_regions(regions)?;
        check_resolve(src.format(), dst.format())?;
        let attachment = vk::FormatFeatureFlags2::COLOR_ATTACHMENT;
        self.require_format_feature(dst, attachment, "COLOR_ATTACHMENT")?;
        let info = vk::ResolveImageInfo2::default()
            .src_image(src.raw())
            .src_image_layout(src_layout)
            .dst_image(dst.raw())
            .dst_image_layout(dst_layout)
            .regions(regions);
        // SAFETY: usages, sample counts and formats checked; the caller
        // vouches for the rest.
        unsafe { self.device().cmd_resolve_image2(self.raw(), &info) };
        self.retain_pair(src, dst);
        Ok(())
    }

    fn require_format_feature(
        &self,
        image: &Image,
        feature: vk::FormatFeatureFlags2,
        name: &'static str,
    ) -> Result<(), CommandError> {
        let features = format_features(self.device_shared(), image.format()).optimal;
        if features.contains(feature) {
            Ok(())
        } else {
            Err(CommandError::MissingFormatFeature {
                format: image.format(),
                feature: name,
            })
        }
    }

    fn require_transfer_pair(&self, src: &Image, dst: &Image) -> Result<(), CommandError> {
        self.require_image_usage(src, vk::ImageUsageFlags::TRANSFER_SRC, "TRANSFER_SRC")?;
        self.require_image_usage(dst, vk::ImageUsageFlags::TRANSFER_DST, "TRANSFER_DST")
    }

    fn retain_pair(&mut self, src: &Arc<Image>, dst: &Arc<Image>) {
        self.retain(src.clone());
        self.retain(dst.clone());
    }
}
