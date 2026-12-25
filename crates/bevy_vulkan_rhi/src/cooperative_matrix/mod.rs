//! Cooperative matrices: the matrix shapes and component types a device
//! multiplies cooperatively across a subgroup, through
//! `VK_KHR_cooperative_matrix` or NVIDIA's earlier
//! `VK_NV_cooperative_matrix`. Shaders use them; the RHI only lists them.

#[cfg(test)]
mod device_tests;

use alloc::vec::Vec;

use ash::vk;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::two_call::enumerate;

/// One matrix shape a device supports: an `m` × `k` matrix A times a
/// `k` × `n` matrix B, plus an `m` × `n` matrix C, gives the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatrixShape {
    /// Rows of A, C and the result.
    pub m: u32,
    /// Columns of B, C and the result.
    pub n: u32,
    /// Columns of A and rows of B.
    pub k: u32,
    /// A's component type.
    pub a: vk::ComponentTypeKHR,
    /// B's component type.
    pub b: vk::ComponentTypeKHR,
    /// C's component type.
    pub c: vk::ComponentTypeKHR,
    /// The result's component type.
    pub result: vk::ComponentTypeKHR,
    /// Whether the sum saturates; never for NVIDIA's extension.
    pub saturating_accumulation: bool,
    /// Which invocations share the matrices.
    pub scope: vk::ScopeKHR,
}

/// The shapes `VK_KHR_cooperative_matrix` offers, or `None` unless it is
/// enabled.
#[expect(unsafe_code, reason = "queries the offered shapes")]
pub fn cooperative_matrix_shapes(
    device: &DeviceShared,
) -> Result<Option<Vec<MatrixShape>>, VulkanError> {
    if !device
        .enabled_extensions()
        .contains(&ash::khr::cooperative_matrix::NAME)
    {
        return Ok(None);
    }
    let instance = &device.instance;
    let functions =
        ash::khr::cooperative_matrix::Instance::new(&instance.entry, &instance.instance);
    // SAFETY: the physical device belongs to the instance the table came
    // from.
    let raw = unsafe {
        functions.get_physical_device_cooperative_matrix_properties(device.physical_device())
    }
    .during("vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR")?;
    let shapes = raw
        .iter()
        .map(|shape| MatrixShape {
            m: shape.m_size,
            n: shape.n_size,
            k: shape.k_size,
            a: shape.a_type,
            b: shape.b_type,
            c: shape.c_type,
            result: shape.result_type,
            saturating_accumulation: shape.saturating_accumulation == vk::TRUE,
            scope: shape.scope,
        })
        .collect();
    Ok(Some(shapes))
}

/// The shapes `VK_NV_cooperative_matrix` offers, or `None` unless it is
/// enabled. ash offers this query only raw.
#[expect(unsafe_code, reason = "queries the offered shapes")]
pub fn nv_cooperative_matrix_shapes(
    device: &DeviceShared,
) -> Result<Option<Vec<MatrixShape>>, VulkanError> {
    if !device
        .enabled_extensions()
        .contains(&ash::nv::cooperative_matrix::NAME)
    {
        return Ok(None);
    }
    let instance = &device.instance;
    let functions = ash::nv::cooperative_matrix::Instance::new(&instance.entry, &instance.instance);
    let list = functions
        .fp()
        .get_physical_device_cooperative_matrix_properties_nv;
    let raw = enumerate(
        "vkGetPhysicalDeviceCooperativeMatrixPropertiesNV",
        |count, shapes: *mut vk::CooperativeMatrixPropertiesNV<'static>| {
            // SAFETY: the physical device belongs to the instance the table
            // came from, and `shapes` is null or holds `count` entries.
            unsafe { list(device.physical_device(), count, shapes) }
        },
    )?;
    let shapes = raw
        .iter()
        .map(|shape| MatrixShape {
            m: shape.m_size,
            n: shape.n_size,
            k: shape.k_size,
            a: shape.a_type,
            b: shape.b_type,
            c: shape.c_type,
            result: shape.d_type,
            saturating_accumulation: false,
            scope: shape.scope,
        })
        .collect();
    Ok(Some(shapes))
}
