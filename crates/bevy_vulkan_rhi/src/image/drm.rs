//! Images tiled by DRM format modifiers: the modifiers a format offers,
//! the ones that fit an image, and the layout the driver chose.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::drm_rules::{
    check_tiled_by_modifier, features_for_usage, memory_plane_aspect, usable_modifiers, DrmModifier,
};
use super::format::{format_features, image_format_properties_with};
use super::{check_limits, check_usage, check_whole, Image, ImageDesc, ImageError, Tiling};
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::external::{check_one, check_support, needs_extension_for, Direction, ExternalSupport};
use crate::memory::{AllocationRequest, MemoryAllocator, MemoryBlock, RawExternal};

const DRM_TILING: vk::ImageTiling = vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT;

/// The DRM format modifiers the device offers for `format`.
pub fn drm_format_modifiers(
    device: &DeviceShared,
    format: vk::Format,
) -> Result<Vec<DrmModifier>, VulkanError> {
    modifier_fns(device)?;
    let mut counted = vk::DrmFormatModifierPropertiesList2EXT::default();
    format_properties(device, format, &mut counted);
    let mut listed = vec![
        vk::DrmFormatModifierProperties2EXT::default();
        counted.drm_format_modifier_count as usize
    ];
    let filled = {
        let mut list = vk::DrmFormatModifierPropertiesList2EXT::default()
            .drm_format_modifier_properties(&mut listed);
        format_properties(device, format, &mut list);
        list.drm_format_modifier_count as usize
    };
    listed.truncate(filled);
    Ok(listed
        .iter()
        .map(|listed| DrmModifier {
            modifier: listed.drm_format_modifier,
            plane_count: listed.drm_format_modifier_plane_count,
            features: listed.drm_format_modifier_tiling_features,
        })
        .collect())
}

/// Every feature `format` has on `device`: with any tiling, DRM format
/// modifiers included when they are enabled, or in buffers.
pub(crate) fn all_features(
    device: &DeviceShared,
    format: vk::Format,
) -> Result<vk::FormatFeatureFlags2, VulkanError> {
    let fixed = format_features(device, format);
    let mut features = fixed.linear | fixed.optimal | fixed.buffer;
    if device.extension_fns.image_drm_format_modifier.is_some() {
        for listed in drm_format_modifiers(device, format)? {
            features |= listed.features;
        }
    }
    Ok(features)
}

/// How the device shares `desc` tiled by `modifier` through `handle`, or
/// `None` when it can't make that image. With no handle the support is
/// empty.
pub(crate) fn modifier_support(
    device: &DeviceShared,
    desc: &ImageDesc<'_>,
    modifier: u64,
    handle: vk::ExternalMemoryHandleTypeFlags,
) -> Result<Option<ExternalSupport>, VulkanError> {
    check_whole(device, desc)?;
    check_usage(device, desc)?;
    let nvidia_rates = device.has(Feature::SHADING_RATE_IMAGE);
    check_tiled_by_modifier(desc, nvidia_rates)?;
    let mutable = desc.flags.contains(vk::ImageCreateFlags::MUTABLE_FORMAT);
    if mutable && desc.view_formats.is_empty() {
        return Err(ImageError::Invalid(
            "mutable images tiled by a DRM format modifier list their view formats",
        )
        .into());
    }
    let mut drm = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let mut format_list = vk::ImageFormatListCreateInfo::default().view_formats(desc.view_formats);
    let mut external_info =
        vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle);
    let mut info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(desc.format)
        .ty(desc.image_type)
        .tiling(DRM_TILING)
        .usage(desc.usage)
        .flags(desc.flags)
        .push_next(&mut drm);
    if !desc.view_formats.is_empty() {
        info = info.push_next(&mut format_list);
    }
    let shares = !handle.is_empty();
    if shares {
        info = info.push_next(&mut external_info);
    }
    let mut external = vk::ExternalImageFormatProperties::default();
    let limits = image_format_properties_with(device, &info, shares.then_some(&mut external))?;
    // An image the limits refuse is one this modifier can't make.
    let fits = limits.is_some_and(|limits| check_limits(desc, &limits).is_ok());
    Ok(fits.then(|| ExternalSupport::from_memory(&external.external_memory_properties)))
}

impl Image {
    /// An image tiled by one of `modifiers`, as the driver picks, whose
    /// memory can be exported as `handle_type`, or as nothing when empty.
    /// Modifiers that don't fit the image are left out of the choice.
    pub fn new_with_modifiers(
        allocator: &Arc<MemoryAllocator>,
        desc: &ImageDesc<'_>,
        modifiers: &[u64],
        handle_type: vk::ExternalMemoryHandleTypeFlags,
    ) -> Result<Arc<Self>, VulkanError> {
        let chosen = fitting_modifiers(allocator.device(), desc, modifiers, handle_type)?;
        let allocate = |request: &AllocationRequest<'_>| -> Result<MemoryBlock, VulkanError> {
            if handle_type.is_empty() {
                allocator.allocate(request)
            } else {
                allocator.allocate_external(request, RawExternal::Export(handle_type))
            }
        };
        Self::create(
            allocator,
            desc,
            Tiling::Modifiers(&chosen),
            handle_type,
            allocate,
        )
    }

    /// The DRM format modifier the image is tiled by.
    pub fn drm_format_modifier(&self) -> Result<u64, VulkanError> {
        if self.tiling != DRM_TILING {
            return Err(ImageError::NotModifierTiled.into());
        }
        let fns = modifier_fns(self.device())?;
        let mut properties = vk::ImageDrmFormatModifierPropertiesEXT::default();
        // SAFETY: the image is alive and tiled by a DRM format modifier.
        unsafe { fns.get_image_drm_format_modifier_properties(self.raw, &mut properties) }
            .during("vkGetImageDrmFormatModifierPropertiesEXT")?;
        Ok(properties.drm_format_modifier)
    }

    /// What the image's format supports with the image's own tiling.
    pub(crate) fn format_features(&self) -> Result<vk::FormatFeatureFlags2, VulkanError> {
        self.features_viewed_as(self.format)
    }

    /// What `format` supports with the image's own tiling.
    pub(crate) fn features_viewed_as(
        &self,
        format: vk::Format,
    ) -> Result<vk::FormatFeatureFlags2, VulkanError> {
        let device = self.device();
        match self.tiling {
            DRM_TILING => {
                let modifier = self.drm_format_modifier()?;
                Ok(offered(device, format, modifier)?.features)
            }
            vk::ImageTiling::LINEAR => Ok(format_features(device, format).linear),
            _ => Ok(format_features(device, format).optimal),
        }
    }

    /// Where each memory plane of the image starts and how its rows are
    /// pitched, as an importer of its memory must repeat.
    pub fn plane_layouts(&self) -> Result<Vec<vk::SubresourceLayout>, VulkanError> {
        let modifier = self.drm_format_modifier()?;
        let device = self.device();
        let plane_count = offered(device, self.format, modifier)?.plane_count;
        (0..plane_count)
            .map(|plane| {
                let aspect_mask = memory_plane_aspect(plane).ok_or(ImageError::Unsupported {
                    format: self.format,
                    reason: "more than four memory planes",
                })?;
                let subresource = vk::ImageSubresource {
                    aspect_mask,
                    mip_level: 0,
                    array_layer: 0,
                };
                // SAFETY: the image is modifier-tiled and has this plane.
                Ok(unsafe {
                    device
                        .raw()
                        .get_image_subresource_layout(self.raw, subresource)
                })
            })
            .collect()
    }
}

/// The device's entry for `modifier` of `format`.
pub(crate) fn offered(
    device: &DeviceShared,
    format: vk::Format,
    modifier: u64,
) -> Result<DrmModifier, VulkanError> {
    drm_format_modifiers(device, format)?
        .into_iter()
        .find(|listed| listed.modifier == modifier)
        .ok_or_else(|| {
            ImageError::Unsupported {
                format,
                reason: "the device doesn't offer this DRM format modifier",
            }
            .into()
        })
}

/// The `candidates` the device can tile `desc` by and share through
/// `handle`. When none fit, the last sharing refusal explains why.
fn fitting_modifiers(
    device: &DeviceShared,
    desc: &ImageDesc<'_>,
    candidates: &[u64],
    handle: vk::ExternalMemoryHandleTypeFlags,
) -> Result<Vec<u64>, VulkanError> {
    if !handle.is_empty() {
        check_one(handle.as_raw())?;
        needs_extension_for(device, handle.as_raw())?;
    }
    let listed = drm_format_modifiers(device, desc.format)?;
    let usable = usable_modifiers(&listed, features_for_usage(desc.usage));
    let mut chosen = Vec::new();
    let mut refusal = None;
    for &modifier in candidates
        .iter()
        .filter(|modifier| usable.contains(modifier))
    {
        let Some(support) = modifier_support(device, desc, modifier, handle)? else {
            continue;
        };
        if handle.is_empty() {
            chosen.push(modifier);
            continue;
        }
        match check_support(&support, handle.as_raw(), Direction::Export) {
            Ok(()) => chosen.push(modifier),
            Err(error) => refusal = Some(error),
        }
    }
    match (chosen.is_empty(), refusal) {
        (false, _) => Ok(chosen),
        (true, Some(refusal)) => Err(refusal.into()),
        (true, None) => Err(ImageError::Unsupported {
            format: desc.format,
            reason: "no offered DRM format modifier fits this image",
        }
        .into()),
    }
}

fn modifier_fns(
    device: &DeviceShared,
) -> Result<&ash::ext::image_drm_format_modifier::Device, ImageError> {
    device
        .extension_fns
        .image_drm_format_modifier
        .as_ref()
        .ok_or(ImageError::ModifiersNotEnabled)
}

/// `vkGetPhysicalDeviceFormatProperties2` with `list` chained.
fn format_properties(
    device: &DeviceShared,
    format: vk::Format,
    list: &mut vk::DrmFormatModifierPropertiesList2EXT<'_>,
) {
    let mut properties = vk::FormatProperties2::default().push_next(list);
    // SAFETY: the physical device belongs to this instance, and the list's
    // pointer is null or has room for its count.
    unsafe {
        device
            .instance
            .instance
            .get_physical_device_format_properties2(
                device.physical_device,
                format,
                &mut properties,
            );
    }
}
