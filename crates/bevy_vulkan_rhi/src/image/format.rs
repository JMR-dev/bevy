//! Format queries and the aspects a format has.

use ash::vk;

use crate::capabilities::format_info::format_info;
pub use crate::capabilities::format_info::Integers;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// What a format supports, per tiling and for buffers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatFeatures {
    /// Features with linear tiling.
    pub linear: vk::FormatFeatureFlags2,
    /// Features with optimal tiling.
    pub optimal: vk::FormatFeatureFlags2,
    /// Features in texel buffers and vertex input.
    pub buffer: vk::FormatFeatureFlags2,
}

/// What `format` supports on `device`.
pub fn format_features(device: &DeviceShared, format: vk::Format) -> FormatFeatures {
    let mut features3 = vk::FormatProperties3::default();
    let mut properties = vk::FormatProperties2::default().push_next(&mut features3);
    // SAFETY: the physical device belongs to the device's instance.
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
    FormatFeatures {
        linear: features3.linear_tiling_features,
        optimal: features3.optimal_tiling_features,
        buffer: features3.buffer_features,
    }
}

/// The first of `candidates` whose optimal tiling has all of `features`.
pub fn first_supported(
    device: &DeviceShared,
    candidates: &[vk::Format],
    features: vk::FormatFeatureFlags2,
) -> Option<vk::Format> {
    candidates
        .iter()
        .copied()
        .find(|&format| format_features(device, format).optimal.contains(features))
}

/// Limits for an image with these parameters, or `None` when the device
/// can't make it at all.
pub(crate) fn image_format_properties(
    device: &DeviceShared,
    info: &vk::PhysicalDeviceImageFormatInfo2<'_>,
) -> Result<Option<vk::ImageFormatProperties>, VulkanError> {
    image_format_properties_with(
        device,
        info,
        None::<&mut vk::ExternalImageFormatProperties<'_>>,
    )
}

/// As [`image_format_properties`], also filling `more`, if given. `info` must
/// chain what that needs, such as an external handle type.
pub(crate) fn image_format_properties_with<T: vk::ExtendsImageFormatProperties2>(
    device: &DeviceShared,
    info: &vk::PhysicalDeviceImageFormatInfo2<'_>,
    more: Option<&mut T>,
) -> Result<Option<vk::ImageFormatProperties>, VulkanError> {
    let mut properties = vk::ImageFormatProperties2::default();
    if let Some(more) = more {
        properties = properties.push_next(more);
    }
    // SAFETY: the physical device belongs to the device's instance.
    let result = unsafe {
        device
            .instance
            .instance
            .get_physical_device_image_format_properties2(
                device.physical_device,
                info,
                &mut properties,
            )
    };
    match result {
        Ok(()) => Ok(Some(properties.image_format_properties)),
        Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => Ok(None),
        Err(result) => Err(VulkanError::Call {
            call: "vkGetPhysicalDeviceImageFormatProperties2",
            result,
        }),
    }
}

/// Whether views can be made of an image with `usage`: not when it is only
/// copied.
pub(crate) fn viewable(usage: vk::ImageUsageFlags) -> bool {
    let copies = vk::ImageUsageFlags::TRANSFER_SRC
        | vk::ImageUsageFlags::TRANSFER_DST
        | vk::ImageUsageFlags::HOST_TRANSFER_EXT;
    !copies.contains(usage)
}

/// The aspects of a whole image of `format`. Multi-planar formats report
/// `COLOR`, which covers every plane in views and barriers.
pub fn aspects(format: vk::Format) -> vk::ImageAspectFlags {
    use vk::Format as F;
    match format {
        F::D16_UNORM | F::X8_D24_UNORM_PACK32 | F::D32_SFLOAT => vk::ImageAspectFlags::DEPTH,
        F::S8_UINT => vk::ImageAspectFlags::STENCIL,
        F::D16_UNORM_S8_UINT | F::D24_UNORM_S8_UINT | F::D32_SFLOAT_S8_UINT => {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        }
        _ => vk::ImageAspectFlags::COLOR,
    }
}

/// Whether shaders see `format`'s texels, or the vertex attributes it
/// describes, as integers; not for formats ash 0.38 doesn't know.
pub fn integers(format: vk::Format) -> Integers {
    format_info(format).map_or(Integers::None, |info| info.integers)
}

/// How many memory planes `format` has: 1, or 2 or 3 for multi-planar
/// YCbCr formats.
pub fn plane_count(format: vk::Format) -> u32 {
    use vk::Format as F;
    match format {
        F::G8_B8_R8_3PLANE_420_UNORM
        | F::G8_B8_R8_3PLANE_422_UNORM
        | F::G8_B8_R8_3PLANE_444_UNORM
        | F::G10X6_B10X6_R10X6_3PLANE_420_UNORM_3PACK16
        | F::G10X6_B10X6_R10X6_3PLANE_422_UNORM_3PACK16
        | F::G10X6_B10X6_R10X6_3PLANE_444_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_444_UNORM_3PACK16
        | F::G16_B16_R16_3PLANE_420_UNORM
        | F::G16_B16_R16_3PLANE_422_UNORM
        | F::G16_B16_R16_3PLANE_444_UNORM => 3,
        F::G8_B8R8_2PLANE_420_UNORM
        | F::G8_B8R8_2PLANE_422_UNORM
        | F::G8_B8R8_2PLANE_444_UNORM
        | F::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_422_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_444_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_444_UNORM_3PACK16
        | F::G16_B16R16_2PLANE_420_UNORM
        | F::G16_B16R16_2PLANE_422_UNORM
        | F::G16_B16R16_2PLANE_444_UNORM => 2,
        _ => 1,
    }
}

/// How many texels of `format` each chroma texel spans across and down; 1
/// where chroma isn't downsampled.
pub(crate) fn chroma_divisor(format: vk::Format) -> (u32, u32) {
    use vk::Format as F;
    match format {
        F::G8_B8_R8_3PLANE_420_UNORM
        | F::G8_B8R8_2PLANE_420_UNORM
        | F::G10X6_B10X6_R10X6_3PLANE_420_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_420_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_420_UNORM_3PACK16
        | F::G16_B16_R16_3PLANE_420_UNORM
        | F::G16_B16R16_2PLANE_420_UNORM => (2, 2),
        F::G8B8G8R8_422_UNORM
        | F::B8G8R8G8_422_UNORM
        | F::G10X6B10X6G10X6R10X6_422_UNORM_4PACK16
        | F::B10X6G10X6R10X6G10X6_422_UNORM_4PACK16
        | F::G12X4B12X4G12X4R12X4_422_UNORM_4PACK16
        | F::B12X4G12X4R12X4G12X4_422_UNORM_4PACK16
        | F::G16B16G16R16_422_UNORM
        | F::B16G16R16G16_422_UNORM
        | F::G8_B8_R8_3PLANE_422_UNORM
        | F::G8_B8R8_2PLANE_422_UNORM
        | F::G10X6_B10X6_R10X6_3PLANE_422_UNORM_3PACK16
        | F::G10X6_B10X6R10X6_2PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4_R12X4_3PLANE_422_UNORM_3PACK16
        | F::G12X4_B12X4R12X4_2PLANE_422_UNORM_3PACK16
        | F::G16_B16_R16_3PLANE_422_UNORM
        | F::G16_B16R16_2PLANE_422_UNORM => (2, 1),
        _ => (1, 1),
    }
}

/// Whether Vulkan lists `format` as needing a YCbCr conversion to sample:
/// the multi-planar formats, those with downsampled chroma, and two that
/// pack full chroma into one plane.
pub(crate) fn needs_conversion(format: vk::Format) -> bool {
    plane_count(format) > 1 || chroma_divisor(format) != (1, 1) || packs_full_chroma(format)
}

/// Whether `format` is a YCbCr one with one plane and chroma as fine as its
/// luma. Unlike the other YCbCr formats, these have alpha.
pub(crate) fn packs_full_chroma(format: vk::Format) -> bool {
    use vk::Format as F;
    matches!(
        format,
        F::R10X6G10X6B10X6A10X6_UNORM_4PACK16 | F::R12X4G12X4B12X4A12X4_UNORM_4PACK16
    )
}

/// Whether `format` stores blocks of texels compressed together. Each family
/// of these formats is numbered together.
pub(crate) fn is_compressed(format: vk::Format) -> bool {
    use vk::Format as F;
    let families = [
        F::BC1_RGB_UNORM_BLOCK..=F::ASTC_12X12_SRGB_BLOCK,
        F::ASTC_4X4_SFLOAT_BLOCK..=F::ASTC_12X12_SFLOAT_BLOCK,
        F::PVRTC1_2BPP_UNORM_BLOCK_IMG..=F::PVRTC2_4BPP_SRGB_BLOCK_IMG,
    ];
    families.iter().any(|family| family.contains(&format))
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::capabilities::generated::FORMAT_TABLES;

    #[test]
    fn aspects_follow_the_format() {
        let cases = [
            (vk::Format::R8G8B8A8_UNORM, vk::ImageAspectFlags::COLOR),
            (vk::Format::D32_SFLOAT, vk::ImageAspectFlags::DEPTH),
            (vk::Format::D16_UNORM, vk::ImageAspectFlags::DEPTH),
            (vk::Format::X8_D24_UNORM_PACK32, vk::ImageAspectFlags::DEPTH),
            (vk::Format::S8_UINT, vk::ImageAspectFlags::STENCIL),
            (
                vk::Format::D24_UNORM_S8_UINT,
                vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
            ),
            (
                vk::Format::D32_SFLOAT_S8_UINT,
                vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
            ),
            (
                vk::Format::G8_B8R8_2PLANE_420_UNORM,
                vk::ImageAspectFlags::COLOR,
            ),
        ];
        for (format, aspect) in cases {
            assert_eq!(aspects(format), aspect, "{format:?}");
        }
    }

    #[test]
    fn planes_are_counted_for_multi_planar_formats() {
        assert_eq!(plane_count(vk::Format::R8G8B8A8_UNORM), 1);
        assert_eq!(plane_count(vk::Format::G8_B8R8_2PLANE_420_UNORM), 2);
        assert_eq!(plane_count(vk::Format::G8_B8_R8_3PLANE_420_UNORM), 3);
        assert_eq!(plane_count(vk::Format::G16_B16R16_2PLANE_444_UNORM), 2);
    }

    /// Vulkan's list holds 34 of the formats ash knows. Their names have
    /// planes, 4:2:2 chroma or four components padded to 16 bits.
    #[test]
    fn conversions_are_needed_for_the_formats_vulkan_lists() {
        let mut listed = 0;
        for info in FORMAT_TABLES.iter().copied().flatten() {
            let name = alloc::format!("{:?}", info.format);
            let parts = ["PLANE", "_422_", "4PACK16"];
            let expected = parts.iter().any(|part| name.contains(part));
            assert_eq!(needs_conversion(info.format), expected, "{name}");
            listed += usize::from(expected);
        }
        assert_eq!(listed, 34);
    }

    #[test]
    fn chroma_is_downsampled_as_the_format_says() {
        let cases = [
            (vk::Format::R8G8B8A8_UNORM, (1, 1)),
            (vk::Format::G8_B8R8_2PLANE_420_UNORM, (2, 2)),
            (vk::Format::G8_B8_R8_3PLANE_422_UNORM, (2, 1)),
            (vk::Format::G8B8G8R8_422_UNORM, (2, 1)),
            (vk::Format::G8_B8_R8_3PLANE_444_UNORM, (1, 1)),
        ];
        for (format, divisor) in cases {
            assert_eq!(chroma_divisor(format), divisor, "{format:?}");
        }
    }
}
