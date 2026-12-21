//! Opacity micromaps attached to a build's triangles: their checks, and
//! Vulkan's form of each attachment, which the triangles chain.

use alloc::boxed::Box;
use alloc::sync::Arc;

use ash::vk;

use super::rules::check_address;
use super::{Geometry, Triangles};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::micromap::{AttachedMicromap, Micromap, MicromapError};

/// An attachment in Vulkan's form, boxed so the triangles chaining it can
/// point at it while the list holding it grows.
pub(crate) type RawAttachment<'a> = Box<vk::AccelerationStructureTrianglesOpacityMicromapEXT<'a>>;

/// Bytes of one micromap index.
const INDEX_SIZE: u64 = 4;

/// `attached` in Vulkan's form, after checking its micromap is built and
/// its indices aligned.
pub(crate) fn raw_attachment<'a>(
    attached: &AttachedMicromap<'a>,
) -> Result<RawAttachment<'a>, VulkanError> {
    if attached.micromap.built().is_none() {
        return Err(MicromapError::Invalid("an attached micromap is built first").into());
    }
    let (index_type, index_address) = match attached.indices {
        Some(indices) => {
            let start = indices.address()?;
            check_address("micromap index address", start, INDEX_SIZE)?;
            (vk::IndexType::UINT32, start)
        }
        None => (vk::IndexType::NONE_KHR, 0),
    };
    Ok(Box::new(
        vk::AccelerationStructureTrianglesOpacityMicromapEXT::default()
            .index_type(index_type)
            .index_buffer(vk::DeviceOrHostAddressConstKHR {
                device_address: index_address,
            })
            .index_stride(INDEX_SIZE)
            .base_triangle(attached.base_triangle)
            .usage_counts(attached.usage_counts)
            .micromap(attached.micromap.raw()),
    ))
}

/// The micromaps `geometries` attach.
pub(crate) fn attached_micromaps<'a>(
    geometries: &'a [Geometry<'a>],
) -> impl Iterator<Item = &'a Arc<Micromap>> {
    geometries.iter().filter_map(|geometry| match geometry {
        Geometry::Triangles(Triangles {
            micromap: Some(attached),
            ..
        }) => Some(attached.micromap),
        _ => None,
    })
}

/// Checks the device enables micromaps when `geometries` attach any.
pub(crate) fn check_attachments(
    device: &DeviceShared,
    geometries: &[Geometry<'_>],
) -> Result<(), VulkanError> {
    if attached_micromaps(geometries).next().is_some() {
        crate::micromap::functions(device)?;
    }
    Ok(())
}
