//! Checks a kernel launch against the device's compute limits, which bound
//! CUDA launches as they bound dispatches. No Vulkan calls.

use super::KernelLaunch;
use crate::commands::CommandError;
use crate::device::DeviceShared;

/// The compute limits a launch must stay within.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LaunchLimits {
    /// `maxComputeWorkGroupCount`.
    pub group_count: [u32; 3],
    /// `maxComputeWorkGroupSize`.
    pub group_size: [u32; 3],
    /// `maxComputeWorkGroupInvocations`.
    pub invocations: u32,
}

impl LaunchLimits {
    pub fn of(device: &DeviceShared) -> Self {
        let limits = device.limits();
        Self {
            group_count: limits.max_compute_work_group_count,
            group_size: limits.max_compute_work_group_size,
            invocations: limits.max_compute_work_group_invocations,
        }
    }
}

/// The first bytes of an ELF file, which cubins are.
const ELF_MAGIC: &[u8] = b"\x7fELF";

/// Checks module data is a cubin, or PTX text ending in the NUL byte CUDA
/// reads it up to.
pub(crate) fn check_module_data(data: &[u8]) -> Result<(), CommandError> {
    if data.starts_with(ELF_MAGIC) || data.last() == Some(&0) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "module data is an ELF cubin or PTX ending in a NUL byte",
        ))
    }
}

/// Checks the grid and block are non-empty and within `limits`.
pub(crate) fn check_launch(
    launch: &KernelLaunch<'_>,
    limits: &LaunchLimits,
) -> Result<(), CommandError> {
    if launch.grid.contains(&0) || launch.block.contains(&0) {
        return Err(CommandError::Invalid(
            "a launch has at least one block of one thread",
        ));
    }
    check_each(launch.grid, limits.group_count, "maxComputeWorkGroupCount")?;
    check_each(launch.block, limits.group_size, "maxComputeWorkGroupSize")?;
    let threads = launch
        .block
        .iter()
        .try_fold(1_u32, |product, &size| product.checked_mul(size))
        .unwrap_or(u32::MAX);
    if threads > limits.invocations {
        return Err(CommandError::OverLimit {
            what: "maxComputeWorkGroupInvocations",
            value: threads,
            max: limits.invocations,
        });
    }
    Ok(())
}

fn check_each(values: [u32; 3], maxima: [u32; 3], what: &'static str) -> Result<(), CommandError> {
    for (value, max) in values.into_iter().zip(maxima) {
        if value > max {
            return Err(CommandError::OverLimit { what, value, max });
        }
    }
    Ok(())
}
