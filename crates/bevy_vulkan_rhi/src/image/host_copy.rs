//! Copies between host memory and images without a command buffer, through
//! `VK_EXT_host_image_copy`.

use ash::vk;

use super::host_copy_rules::{check_level, check_region, check_transition};
use super::{Image, ImageError};
use crate::error::{VkResultExt, VulkanError};
use crate::sparse::mip_extent;

/// The texels of one mip level and layer range that a host copy moves, laid
/// out tightly in host memory unless row length or image height say otherwise.
#[derive(Clone, Copy, Debug)]
pub struct HostImageRegion {
    /// Mip level, layers and aspect. Copies to and from host memory take
    /// one aspect at a time.
    pub subresource: vk::ImageSubresourceLayers,
    /// First texel in the image.
    pub offset: vk::Offset3D,
    /// Texels copied.
    pub extent: vk::Extent3D,
    /// Texels per row in host memory; 0 for tightly packed.
    pub row_length: u32,
    /// Rows per image in host memory; 0 for tightly packed.
    pub image_height: u32,
}

impl HostImageRegion {
    /// One `aspect` of all of mip level `level`, every layer, tightly
    /// packed. Fails unless the image has the level and `aspect` is one
    /// aspect of its format. Multi-planar formats are refused, since their
    /// planes can differ in size: fill in the fields for each plane.
    pub fn whole_level(
        image: &Image,
        level: u32,
        aspect: vk::ImageAspectFlags,
    ) -> Result<Self, ImageError> {
        check_level(image.format(), image.mip_levels(), level, aspect)?;
        Ok(Self {
            subresource: vk::ImageSubresourceLayers {
                aspect_mask: aspect,
                mip_level: level,
                base_array_layer: 0,
                layer_count: image.array_layers(),
            },
            offset: vk::Offset3D::default(),
            extent: mip_extent(image.extent(), level),
            row_length: 0,
            image_height: 0,
        })
    }

    /// The same texels as an image-to-image copy at the same place.
    pub fn as_image_copy(&self) -> vk::ImageCopy2<'static> {
        vk::ImageCopy2::default()
            .src_subresource(self.subresource)
            .src_offset(self.offset)
            .dst_subresource(self.subresource)
            .dst_offset(self.offset)
            .extent(self.extent)
    }
}

impl Image {
    /// Moves `range`, which must be in the image, from `old` to `new`
    /// layout on the host.
    ///
    /// # Safety
    /// No submitted work may use the image. `old` must be `UNDEFINED`,
    /// discarding the contents, or both the current layout and one of the
    /// device's `pCopySrcLayouts`. `new` must be one of its
    /// `pCopyDstLayouts`, both from
    /// `VkPhysicalDeviceHostImageCopyProperties`, and one the image's usage
    /// allows. The range names both depth and stencil when the format has
    /// both, unless `separateDepthStencilLayouts` is on.
    pub unsafe fn transition_on_host(
        &self,
        old: vk::ImageLayout,
        new: vk::ImageLayout,
        range: vk::ImageSubresourceRange,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
        check_transition(&self.facts(), range)?;
        let transition = [vk::HostImageLayoutTransitionInfoEXT::default()
            .image(self.raw)
            .old_layout(old)
            .new_layout(new)
            .subresource_range(range)];
        // SAFETY: checked usage and range; the caller vouches for GPU use and
        // layouts.
        unsafe { fns.transition_image_layout(&transition) }.during("vkTransitionImageLayoutEXT")
    }

    /// Writes `data` into `region` of the image, which is in `layout`. Fails
    /// unless the region is one aspect of texels the image has.
    ///
    /// # Safety
    /// No submitted work may use the image; `layout` must be its current
    /// layout and one of the device's `pCopyDstLayouts`; `data` must hold
    /// every texel the region describes. In a block-compressed image, the
    /// region and its rows must be made of whole blocks.
    pub unsafe fn write_from_host(
        &self,
        layout: vk::ImageLayout,
        data: &[u8],
        region: &HostImageRegion,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
        check_region(&self.facts(), region)?;
        let regions = [vk::MemoryToImageCopyEXT::default()
            .host_pointer(data.as_ptr().cast())
            .memory_row_length(region.row_length)
            .memory_image_height(region.image_height)
            .image_subresource(region.subresource)
            .image_offset(region.offset)
            .image_extent(region.extent)];
        let info = vk::CopyMemoryToImageInfoEXT::default()
            .dst_image(self.raw)
            .dst_image_layout(layout)
            .regions(&regions);
        // SAFETY: checked usage and region; the caller vouches for the rest.
        unsafe { fns.copy_memory_to_image(&info) }.during("vkCopyMemoryToImageEXT")
    }

    /// Reads `region` of the image, which is in `layout`, into `data`. Fails
    /// unless the region is one aspect of texels the image has.
    ///
    /// # Safety
    /// As for [`Self::write_from_host`], with `layout` one of the device's
    /// `pCopySrcLayouts`, and `data` large enough to receive every texel of
    /// the region.
    pub unsafe fn read_to_host(
        &self,
        layout: vk::ImageLayout,
        data: &mut [u8],
        region: &HostImageRegion,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
        check_region(&self.facts(), region)?;
        let regions = [vk::ImageToMemoryCopyEXT::default()
            .host_pointer(data.as_mut_ptr().cast())
            .memory_row_length(region.row_length)
            .memory_image_height(region.image_height)
            .image_subresource(region.subresource)
            .image_offset(region.offset)
            .image_extent(region.extent)];
        let info = vk::CopyImageToMemoryInfoEXT::default()
            .src_image(self.raw)
            .src_image_layout(layout)
            .regions(&regions);
        // SAFETY: checked usage and region; the caller vouches for the rest.
        unsafe { fns.copy_image_to_memory(&info) }.during("vkCopyImageToMemoryEXT")
    }

    /// Copies `regions` from `src` to `dst`, of the same device and created
    /// alike, on the host.
    ///
    /// # Safety
    /// No submitted work may use either image; the layouts must be current
    /// and allowed for host copies; the regions must lie within both images
    /// and on whole blocks of compressed formats, each with a null `p_next`.
    ///
    /// Images don't record all they were created with, so the caller vouches
    /// that these are the same for both: the descriptions' video profiles
    /// and optical flow usage, the external memory handle type, and the DRM
    /// format modifiers offered or, for imports, the modifier and its plane
    /// layouts.
    pub unsafe fn copy_on_host(
        src: &Image,
        src_layout: vk::ImageLayout,
        dst: &Image,
        dst_layout: vk::ImageLayout,
        regions: &[vk::ImageCopy2<'_>],
    ) -> Result<(), VulkanError> {
        let refusal = ImageError::Invalid("the destination image is from another device");
        src.device().require_same(dst.device(), refusal)?;
        let fns = src.host_copy_fns()?;
        dst.host_copy_fns()?;
        if src.facts() != dst.facts() || src.tiling != dst.tiling {
            return Err(ImageError::Invalid("host copies need images created alike").into());
        }
        let info = vk::CopyImageToImageInfoEXT::default()
            .src_image(src.raw)
            .src_image_layout(src_layout)
            .dst_image(dst.raw)
            .dst_image_layout(dst_layout)
            .regions(regions);
        // SAFETY: checked devices, usages and descriptions; the caller
        // vouches for the rest.
        unsafe { fns.copy_image_to_image(&info) }.during("vkCopyImageToImageEXT")
    }

    /// The extension's functions, once the device has them and the image
    /// allows host transfers.
    fn host_copy_fns(&self) -> Result<&ash::ext::host_image_copy::Device, ImageError> {
        let device = self.device();
        let feature = device
            .enabled_features()
            .get::<vk::PhysicalDeviceHostImageCopyFeaturesEXT>()
            .is_some_and(|f| f.host_image_copy == vk::TRUE);
        let fns = device
            .extension_fns
            .host_image_copy
            .as_ref()
            .filter(|_| feature)
            .ok_or(ImageError::HostCopyNotEnabled)?;
        if !self.usage.contains(vk::ImageUsageFlags::HOST_TRANSFER_EXT) {
            return Err(ImageError::MissingUsage("HOST_TRANSFER"));
        }
        Ok(fns)
    }
}
