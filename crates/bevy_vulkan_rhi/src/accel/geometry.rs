//! Turning geometries into Vulkan's form, and asking how large a build's
//! structure and scratch memory must be.

use alloc::vec::Vec;
use core::ptr;

use ash::vk;

use super::attached::{check_attachment_devices, check_attachments, raw_attachment, RawAttachment};
use super::object::{accel_limits, functions};
use super::rules::{
    build_flag_features, check_address, check_build_flags, check_geometry_flags, check_index_type,
    check_shapes, check_stride, vertex_alignment,
};
use super::{AccelError, Geometry, Level, Shape, Triangles};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::image::format::format_features;

/// What a build needs: the structure's size and its scratch memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildSizes {
    /// Bytes the structure needs.
    pub structure: u64,
    /// Scratch bytes a fresh build needs.
    pub build_scratch: u64,
    /// Scratch bytes an update needs.
    pub update_scratch: u64,
}

/// What a build of `geometries` into a `level` structure with `flags`
/// needs.
pub fn build_sizes(
    device: &DeviceShared,
    level: Level,
    flags: vk::BuildAccelerationStructureFlagsKHR,
    geometries: &[Geometry<'_>],
) -> Result<BuildSizes, VulkanError> {
    Ok(sized_geometries(device, level, flags, geometries)?.sizes)
}

/// A build's geometries in Vulkan's form, as they were checked, and the
/// memory the device needs for the build.
pub(crate) struct SizedGeometries<'a> {
    pub raw: RawGeometries<'a>,
    pub sizes: BuildSizes,
    /// What the address of the scratch memory must be a multiple of.
    pub scratch_alignment: u64,
}

/// Checks a build of `geometries` into a `level` structure with `flags`
/// against the device, and asks it what the build needs.
pub(crate) fn sized_geometries<'a>(
    device: &DeviceShared,
    level: Level,
    flags: vk::BuildAccelerationStructureFlagsKHR,
    geometries: &[Geometry<'a>],
) -> Result<SizedGeometries<'a>, VulkanError> {
    let fns = functions(device)?;
    check_flags(device, flags)?;
    let shapes: Vec<Shape> = geometries.iter().map(Geometry::shape).collect();
    let limits = accel_limits(device)?;
    check_shapes(level, &shapes, &limits)?;
    geometries
        .iter()
        .try_for_each(|geometry| check_layout(device, geometry))?;
    check_attachments(device, geometries)?;
    let raw = raw_geometries(geometries)?;
    // Last, so that whatever else is wrong is still named first.
    check_attachment_devices(device, geometries)?;
    let info = build_info(level, flags, &raw.geometries);
    let counts: Vec<u32> = raw
        .ranges
        .iter()
        .map(|range| range.primitive_count)
        .collect();
    let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
    // SAFETY: the geometries were checked and the counts match them, and
    // the micromaps they attach are this device's.
    unsafe {
        fns.get_acceleration_structure_build_sizes(
            vk::AccelerationStructureBuildTypeKHR::DEVICE,
            &info,
            &counts,
            &mut sizes,
        );
    }
    let sizes = BuildSizes {
        structure: sizes.acceleration_structure_size,
        build_scratch: sizes.build_scratch_size,
        update_scratch: sizes.update_scratch_size,
    };
    Ok(SizedGeometries {
        raw,
        sizes,
        scratch_alignment: limits.scratch_alignment,
    })
}

/// Checks a geometry's strides, vertex format and vertex address.
fn check_layout(device: &DeviceShared, geometry: &Geometry<'_>) -> Result<(), VulkanError> {
    match geometry {
        Geometry::Triangles(triangles) => {
            let needed = vk::FormatFeatureFlags2::ACCELERATION_STRUCTURE_VERTEX_BUFFER_KHR;
            if !format_features(device, triangles.format)
                .buffer
                .contains(needed)
            {
                return Err(
                    AccelError::Invalid("the vertex format is one the device builds from").into(),
                );
            }
            let alignment = vertex_alignment(triangles.format);
            check_stride("vertex stride", triangles.stride, alignment.stride)?;
            let start = triangles.vertices.address()?;
            check_address("vertex address", start, alignment.address)?;
        }
        Geometry::Aabbs { stride, .. } => check_stride("box stride", *stride, 8)?,
        Geometry::Instances { .. } => {}
    }
    Ok(())
}

/// Checks build `flags`, and that the device enables the features they
/// need.
fn check_flags(
    device: &DeviceShared,
    flags: vk::BuildAccelerationStructureFlagsKHR,
) -> Result<(), AccelError> {
    check_build_flags(flags)?;
    match build_flag_features(flags)
        .into_iter()
        .find(|feature| !device.has(*feature))
    {
        Some(missing) => Err(AccelError::FeatureNotEnabled(missing.name())),
        None => Ok(()),
    }
}

/// A build's info, without its mode, structures or scratch.
pub(crate) fn build_info<'a>(
    level: Level,
    flags: vk::BuildAccelerationStructureFlagsKHR,
    geometries: &'a [vk::AccelerationStructureGeometryKHR<'a>],
) -> vk::AccelerationStructureBuildGeometryInfoKHR<'a> {
    let ty = match level {
        Level::Top => vk::AccelerationStructureTypeKHR::TOP_LEVEL,
        Level::Bottom => vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
    };
    vk::AccelerationStructureBuildGeometryInfoKHR::default()
        .ty(ty)
        .flags(flags)
        .geometries(geometries)
}

/// A build's geometries in Vulkan's form, with their primitive counts and
/// the micromap attachments their triangles chain.
pub(crate) struct RawGeometries<'a> {
    pub geometries: Vec<vk::AccelerationStructureGeometryKHR<'static>>,
    pub ranges: Vec<vk::AccelerationStructureBuildRangeInfoKHR>,
    /// What `geometries` point at, so kept as long as they are.
    _attachments: Vec<RawAttachment<'a>>,
}

/// Each geometry in Vulkan's form, with its primitive count, after
/// checking its inputs' usage and alignment.
fn raw_geometries<'a>(geometries: &[Geometry<'a>]) -> Result<RawGeometries<'a>, VulkanError> {
    let mut raw = Vec::with_capacity(geometries.len());
    let mut ranges = Vec::with_capacity(geometries.len());
    let mut attachments = Vec::new();
    for geometry in geometries {
        for input in geometry.inputs() {
            let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
            if !input.buffer.usage().contains(usage) {
                return Err(AccelError::Invalid(
                    "build inputs need ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY usage",
                )
                .into());
            }
        }
        let (data, ty, flags, count) = raw_data(geometry, &mut attachments)?;
        check_geometry_flags(flags)?;
        raw.push(
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(ty)
                .geometry(data)
                .flags(flags),
        );
        ranges.push(vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(count));
    }
    Ok(RawGeometries {
        geometries: raw,
        ranges,
        _attachments: attachments,
    })
}

type RawData = (
    vk::AccelerationStructureGeometryDataKHR<'static>,
    vk::GeometryTypeKHR,
    vk::GeometryFlagsKHR,
    u32,
);

fn raw_data<'a>(
    geometry: &Geometry<'a>,
    attachments: &mut Vec<RawAttachment<'a>>,
) -> Result<RawData, VulkanError> {
    let address = |address| vk::DeviceOrHostAddressConstKHR {
        device_address: address,
    };
    Ok(match *geometry {
        Geometry::Triangles(triangles) => {
            let mut raw = raw_triangles(&triangles)?;
            if let Some(attached) = &triangles.micromap {
                let attachment = raw_attachment(attached, triangles.count)?;
                // The box keeps its address while `attachments` grows.
                raw.p_next = ptr::from_ref(attachment.as_ref()).cast();
                attachments.push(attachment);
            }
            let (flags, count) = (triangles.flags, triangles.count);
            let data = vk::AccelerationStructureGeometryDataKHR { triangles: raw };
            (data, vk::GeometryTypeKHR::TRIANGLES, flags, count)
        }
        Geometry::Aabbs {
            boxes,
            stride,
            count,
            flags,
        } => {
            let start = boxes.address()?;
            check_address("box address", start, 8)?;
            let aabbs = vk::AccelerationStructureGeometryAabbsDataKHR::default()
                .data(address(start))
                .stride(stride);
            let data = vk::AccelerationStructureGeometryDataKHR { aabbs };
            (data, vk::GeometryTypeKHR::AABBS, flags, count)
        }
        Geometry::Instances {
            instances,
            count,
            flags,
        } => {
            let start = instances.address()?;
            check_address("instance address", start, 16)?;
            let instances =
                vk::AccelerationStructureGeometryInstancesDataKHR::default().data(address(start));
            let data = vk::AccelerationStructureGeometryDataKHR { instances };
            (data, vk::GeometryTypeKHR::INSTANCES, flags, count)
        }
    })
}

fn raw_triangles(
    triangles: &Triangles<'_>,
) -> Result<vk::AccelerationStructureGeometryTrianglesDataKHR<'static>, VulkanError> {
    let Triangles {
        vertices,
        format,
        stride,
        max_vertex,
        indices,
        transform,
        ..
    } = *triangles;
    let address = |address| vk::DeviceOrHostAddressConstKHR {
        device_address: address,
    };
    let mut triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(format)
        .vertex_data(address(vertices.address()?))
        .vertex_stride(stride)
        .max_vertex(max_vertex)
        .index_type(vk::IndexType::NONE_KHR);
    if let Some(indices) = indices {
        check_index_type(indices.index_type)?;
        let start = indices.slice.address()?;
        let size = if indices.index_type == vk::IndexType::UINT16 {
            2
        } else {
            4
        };
        check_address("index address", start, size)?;
        triangles = triangles
            .index_type(indices.index_type)
            .index_data(address(start));
    }
    if let Some(transform) = transform {
        let start = transform.address()?;
        check_address("transform address", start, 16)?;
        triangles = triangles.transform_data(address(start));
    }
    Ok(triangles)
}
