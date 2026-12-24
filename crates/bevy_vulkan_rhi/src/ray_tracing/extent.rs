//! How many rays one trace may launch. Pure: no Vulkan calls.

use super::RayTracingError;

/// The limits a trace's width, height and depth fall under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceLimits {
    /// `maxComputeWorkGroupCount`.
    pub group_count: [u32; 3],
    /// `maxComputeWorkGroupSize`.
    pub group_size: [u32; 3],
    /// `maxRayDispatchInvocationCount`.
    pub max_invocations: u32,
}

/// Checks a trace of `extent` rays: each dimension within the workgroup
/// count times the workgroup size, and all of them within the dispatch
/// limit.
pub fn check_extent(extent: [u32; 3], limits: &TraceLimits) -> Result<(), RayTracingError> {
    for ((value, count), size) in extent
        .into_iter()
        .zip(limits.group_count)
        .zip(limits.group_size)
    {
        let max = u64::from(count) * u64::from(size);
        if u64::from(value) > max {
            return Err(RayTracingError::Limit {
                what: "a trace's dimension",
                value: u64::from(value),
                max,
            });
        }
    }
    let rays = extent
        .into_iter()
        .map(u64::from)
        .fold(1, u64::saturating_mul);
    let max = u64::from(limits.max_invocations);
    if rays > max {
        return Err(RayTracingError::Limit {
            what: "the rays in one trace",
            value: rays,
            max,
        });
    }
    Ok(())
}
