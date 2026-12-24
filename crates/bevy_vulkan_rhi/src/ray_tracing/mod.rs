//! Ray tracing pipelines: shader groups, shader binding tables and the
//! handles that fill them.

#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets and records traces")]
mod device_tests;
mod error;
mod extent;
#[cfg(test)]
mod extent_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records deferred, direct and indirect traces")]
mod extras_device_tests;
mod groups;
#[cfg(test)]
mod groups_tests;
#[cfg(test)]
mod identifier_library_tests;
mod indirect;
#[cfg(test)]
mod indirect_tests;
mod library;
#[cfg(test)]
#[expect(unsafe_code, reason = "records traces through linked pipelines")]
mod library_device_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records ray queries")]
mod position_fetch_tests;
mod sbt;
#[cfg(test)]
mod sbt_tests;
mod support;
mod table;
mod table_rules;
#[cfg(test)]
mod table_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets and records traces")]
pub(crate) mod test_pipeline;

pub use self::error::RayTracingError;
pub use self::extent::{check_extent, TraceLimits};
pub(crate) use self::groups::check_promised_hits;
pub use self::groups::{check_groups, check_recursion, ShaderGroup};
pub use self::indirect::{indirect2_arguments, INDIRECT2_SIZE};
pub(crate) use self::library::check_library_flags;
pub use self::library::{
    check_linking, check_replay_handles, LibraryInterface, LinkedLibrary, Linking,
};
pub use self::sbt::{SbtGroups, SbtLayout, SbtLimits, SbtRegion, SbtRegionKind};
pub(crate) use self::support::functions;
pub use self::support::{ray_tracing_limits, RayTracingLimits};
pub use self::table::ShaderBindingTable;
pub(crate) use self::table_rules::MadeGroup;
