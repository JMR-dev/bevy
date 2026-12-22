//! NVIDIA's image view handles and addresses (`VK_NVX_image_view_handle`),
//! which CUDA interop and NVIDIA's own tools read views through. ash
//! offers these calls only raw.

use ash::vk;

use super::{ImageError, ImageView};
use crate::commands::CommandError;
use crate::error::{VkResultExt, VulkanError};
use crate::sampler::Sampler;

/// Checks a handle for `descriptor_type` suits a view with `usage`, and a
/// sampler comes exactly with combined image samplers.
pub(super) fn check_handle_request(
    descriptor_type: vk::DescriptorType,
    usage: vk::ImageUsageFlags,
    has_sampler: bool,
) -> Result<(), ImageError> {
    let (needed, wants_sampler) = match descriptor_type {
        vk::DescriptorType::SAMPLED_IMAGE => (vk::ImageUsageFlags::SAMPLED, false),
        vk::DescriptorType::STORAGE_IMAGE => (vk::ImageUsageFlags::STORAGE, false),
        vk::DescriptorType::COMBINED_IMAGE_SAMPLER => (vk::ImageUsageFlags::SAMPLED, true),
        _ => {
            return Err(ImageError::Invalid(
                "view handles are for sampled, storage or combined image descriptors",
            ))
        }
    };
    if !usage.contains(needed) {
        return Err(ImageError::Invalid(
            "the view lacks the usage its descriptor type needs",
        ));
    }
    if has_sampler != wants_sampler {
        return Err(ImageError::Invalid(
            "a sampler comes with combined image samplers, and only with them",
        ));
    }
    Ok(())
}

impl ImageView {
    /// The view's handle for a `descriptor_type` descriptor, with
    /// `sampler` for combined image samplers.
    pub fn nvx_handle(
        &self,
        descriptor_type: vk::DescriptorType,
        sampler: Option<&Sampler>,
    ) -> Result<u32, VulkanError> {
        let fns = self.nvx_fns()?;
        check_handle_request(descriptor_type, self.usage(), sampler.is_some())?;
        if let Some(sampler) = sampler {
            let refusal = ImageError::Invalid("the sampler is from another device");
            self.image()
                .device()
                .require_same(sampler.device(), refusal)?;
        }
        let info = vk::ImageViewHandleInfoNVX::default()
            .image_view(self.raw())
            .descriptor_type(descriptor_type)
            .sampler(sampler.map_or(vk::Sampler::null(), Sampler::raw));
        let get = fns.get_image_view_handle_nvx;
        let device = self.image().device().raw().handle();
        // SAFETY: the extension is enabled, and the view and sampler are
        // alive and belong to this device.
        Ok(unsafe { get(device, &info) })
    }

    /// The view's GPU address and size.
    pub fn nvx_address(&self) -> Result<(vk::DeviceAddress, vk::DeviceSize), VulkanError> {
        let fns = self.nvx_fns()?;
        let mut properties = vk::ImageViewAddressPropertiesNVX::default();
        let get = fns.get_image_view_address_nvx;
        let device = self.image().device().raw().handle();
        // SAFETY: the extension is enabled, the view is alive, and
        // `properties` is a valid output.
        unsafe { get(device, self.raw(), &mut properties) }
            .result()
            .during("vkGetImageViewAddressNVX")?;
        Ok((properties.device_address, properties.size))
    }

    fn nvx_fns(&self) -> Result<&ash::nvx::image_view_handle::DeviceFn, CommandError> {
        self.image()
            .device()
            .extension_fns
            .image_view_handle
            .as_ref()
            .map(ash::nvx::image_view_handle::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_NVX_image_view_handle"))
    }
}
