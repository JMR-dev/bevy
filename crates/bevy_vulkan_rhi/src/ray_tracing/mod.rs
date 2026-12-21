//! Ray tracing pipelines: shader groups, shader binding tables and the
//! handles that fill them.

#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets and records traces")]
mod device_tests;
mod error;
mod extent;
#[cfg(test)]
mod extent_tests;
mod groups;
#[cfg(test)]
mod groups_tests;
mod sbt;
#[cfg(test)]
mod sbt_tests;
mod support;
mod table;

pub use self::error::RayTracingError;
pub use self::extent::{check_extent, TraceLimits};
pub use self::groups::{check_groups, check_recursion, ShaderGroup};
pub use self::sbt::{SbtGroups, SbtLayout, SbtLimits, SbtRegion, SbtRegionKind};
pub(crate) use self::support::functions;
pub use self::support::{ray_tracing_limits, RayTracingLimits};
pub use self::table::ShaderBindingTable;
