//! Opacity micromaps attached to a build's triangles: their checks, and
//! Vulkan's form of each attachment, which the triangles chain.

use alloc::boxed::Box;
use alloc::sync::Arc;

use ash::vk;

use super::rules::check_address;
use super::{Geometry, Triangles};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::micromap::{
    check_unindexed, check_usage_levels, micromap_limits, AttachedMicromap, Micromap, MicromapError,
};

/// An attachment in Vulkan's form, boxed so the triangles chaining it can
/// point at it while the list holding it grows.
pub(crate) type RawAttachment<'a> = Box<vk::AccelerationStructureTrianglesOpacityMicromapEXT<'a>>;

/// Bytes of one micromap index.
const INDEX_SIZE: u64 = 4;

/// `attached` to `count` triangles in Vulkan's form, after checking its
/// micromap is built, and its indices aligned or, without any, its
/// triangles enough.
pub(crate) fn raw_attachment<'a>(
    attached: &AttachedMicromap<'a>,
    count: u32,
) -> Result<RawAttachment<'a>, VulkanError> {
    let built = attached.micromap.built().ok_or(MicromapError::Invalid(
        "an attached micromap is built first",
    ))?;
    let (index_type, index_address) = match attached.indices {
        Some(indices) => {
            let start = indices.address()?;
            check_address("micromap index address", start, INDEX_SIZE)?;
            (vk::IndexType::UINT32, start)
        }
        None => {
            if let Some(triangles) = built.triangles {
                check_unindexed(attached.base_triangle, count, triangles)?;
            }
            (vk::IndexType::NONE_KHR, 0)
        }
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
    attachments(geometries).map(|attached| attached.micromap)
}

fn attachments<'a>(
    geometries: &'a [Geometry<'a>],
) -> impl Iterator<Item = &'a AttachedMicromap<'a>> {
    geometries.iter().filter_map(|geometry| match geometry {
        Geometry::Triangles(Triangles {
            micromap: Some(attached),
            ..
        }) => Some(attached),
        _ => None,
    })
}

/// Checks every micromap that `geometries` attach was made on `device`,
/// whose driver a size query hands them to.
pub(crate) fn check_attachment_devices(
    device: &DeviceShared,
    geometries: &[Geometry<'_>],
) -> Result<(), MicromapError> {
    let refusal = MicromapError::Invalid("the micromap is from another device");
    attached_micromaps(geometries)
        .try_for_each(|micromap| device.require_same(micromap.device(), refusal))
}

/// Checks the device enables micromaps when `geometries` attach any, and
/// can build each level they count.
pub(crate) fn check_attachments(
    device: &DeviceShared,
    geometries: &[Geometry<'_>],
) -> Result<(), VulkanError> {
    for attached in attachments(geometries) {
        crate::micromap::functions(device)?;
        check_usage_levels(attached.usage_counts, micromap_limits(device)?)?;
    }
    Ok(())
}
