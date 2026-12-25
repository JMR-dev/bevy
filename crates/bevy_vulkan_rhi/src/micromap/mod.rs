//! Opacity micromaps (`VK_EXT_opacity_micromap`): per-triangle opacity at
//! a finer grain than the triangle, built on the device and attached to
//! bottom-level acceleration structures.

mod desc;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records micromap builds, copies, queries and traces"
)]
mod device_tests;
#[expect(unsafe_code, reason = "creates, sizes and destroys micromaps")]
mod object;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod other_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records micromap commands that are refused")]
mod refusal_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "rebuilds and copies bottom levels")]
mod release_device_tests;
mod rules;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records into lists that are never submitted")]
mod test_checks;
#[cfg(test)]
#[expect(unsafe_code, reason = "records into lists that are never submitted")]
mod test_retention;

pub use self::desc::{AttachedMicromap, MicromapBuildDesc};
pub(crate) use self::object::{functions, micromap_limits, MicromapRecord};
pub use self::object::{micromap_build_sizes, Micromap, MicromapSizes};
pub use self::rules::{
    attached_usage_counts, check_triangles, data_bytes, index_bytes, triangle_bytes, usage_counts,
    MicromapError, MicromapLimits, MicromapTriangle, OpacityFormat, OpacityIndex, TRIANGLE_SIZE,
};
pub(crate) use self::rules::{check_unindexed, check_usage_levels};
