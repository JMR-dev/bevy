//! Copies between host memory and images without a command buffer, through
//! `VK_EXT_host_image_copy`.

use ash::vk;

use super::format::{aspects, plane_count};
use super::{Image, ImageError};
use crate::error::{VkResultExt, VulkanError};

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
        let extent = image.extent();
        let shrink = |size: u32| (size >> level).max(1);
        Ok(Self {
            subresource: vk::ImageSubresourceLayers {
                aspect_mask: aspect,
                mip_level: level,
                base_array_layer: 0,
                layer_count: image.array_layers(),
            },
            offset: vk::Offset3D::default(),
            extent: vk::Extent3D {
                width: shrink(extent.width),
                height: shrink(extent.height),
                depth: shrink(extent.depth),
            },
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

/// Checks a host copy can move all of `level`'s `aspect`, in an image of
/// `format` with `mip_levels` levels.
pub(super) fn check_level(
    format: vk::Format,
    mip_levels: u32,
    level: u32,
    aspect: vk::ImageAspectFlags,
) -> Result<(), ImageError> {
    if level >= mip_levels {
        return Err(ImageError::Invalid("the image has no such mip level"));
    }
    if plane_count(format) > 1 {
        return Err(ImageError::Invalid(
            "the planes of a multi-planar image are copied by their own regions",
        ));
    }
    if aspect.as_raw().count_ones() != 1 || !aspects(format).contains(aspect) {
        return Err(ImageError::Invalid(
            "a host copy moves one aspect of the image's format",
        ));
    }
    Ok(())
}

impl Image {
    /// Moves `range` from `old` to `new` layout on the host.
    ///
    /// # Safety
    /// No submitted work may use the image, and `old` must be its current
    /// layout (or `UNDEFINED`, discarding the contents).
    pub unsafe fn transition_on_host(
        &self,
        old: vk::ImageLayout,
        new: vk::ImageLayout,
        range: vk::ImageSubresourceRange,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
        let transition = [vk::HostImageLayoutTransitionInfoEXT::default()
            .image(self.raw)
            .old_layout(old)
            .new_layout(new)
            .subresource_range(range)];
        // SAFETY: checked usage; the caller vouches for GPU use and layout.
        unsafe { fns.transition_image_layout(&transition) }.during("vkTransitionImageLayoutEXT")
    }

    /// Writes `data` into `region` of the image, which is in `layout`.
    ///
    /// # Safety
    /// No submitted work may use the image; `layout` must be its current
    /// layout and one the device allows for host copies; `data` must hold
    /// every texel the region describes.
    pub unsafe fn write_from_host(
        &self,
        layout: vk::ImageLayout,
        data: &[u8],
        region: &HostImageRegion,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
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
        // SAFETY: checked usage; the caller vouches for the rest.
        unsafe { fns.copy_memory_to_image(&info) }.during("vkCopyMemoryToImageEXT")
    }

    /// Reads `region` of the image, which is in `layout`, into `data`.
    ///
    /// # Safety
    /// As for [`Self::write_from_host`], with `data` large enough to receive
    /// every texel of the region.
    pub unsafe fn read_to_host(
        &self,
        layout: vk::ImageLayout,
        data: &mut [u8],
        region: &HostImageRegion,
    ) -> Result<(), VulkanError> {
        let fns = self.host_copy_fns()?;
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
        // SAFETY: checked usage; the caller vouches for the rest.
        unsafe { fns.copy_image_to_memory(&info) }.during("vkCopyImageToMemoryEXT")
    }

    /// Copies `regions` from `src` to `dst` on the host.
    ///
    /// # Safety
    /// No submitted work may use either image; the layouts must be current
    /// and allowed for host copies; the regions must lie within both images.
    pub unsafe fn copy_on_host(
        src: &Image,
        src_layout: vk::ImageLayout,
        dst: &Image,
        dst_layout: vk::ImageLayout,
        regions: &[vk::ImageCopy2<'_>],
    ) -> Result<(), VulkanError> {
        let fns = src.host_copy_fns()?;
        dst.host_copy_fns()?;
        let info = vk::CopyImageToImageInfoEXT::default()
            .src_image(src.raw)
            .src_image_layout(src_layout)
            .dst_image(dst.raw)
            .dst_image_layout(dst_layout)
            .regions(regions);
        // SAFETY: checked usages; the caller vouches for the rest.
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
