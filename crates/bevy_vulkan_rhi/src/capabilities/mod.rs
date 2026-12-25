//! What a Vulkan implementation offers, and what to ask it for.

pub(crate) mod capability;
#[cfg(test)]
mod capability_tests;
#[cfg(test)]
pub(crate) mod command_set;
pub mod extension_info;
pub mod feature_info;
mod feature_names;
pub(crate) mod feature_rules;
#[cfg(test)]
mod feature_rules_tests;
pub mod feature_set;
pub(crate) mod format_info;
pub mod generated;
#[expect(unsafe_code, reason = "enumerates layers' device extensions")]
mod layer_extensions;
#[cfg(test)]
pub(crate) mod lookup_tests;
#[expect(unsafe_code, reason = "queries the driver through ash")]
pub mod query;
#[expect(
    unsafe_code,
    reason = "the VkBool32 view of feature structs and raw pNext chains"
)]
pub(crate) mod raw_features;
pub mod registry;
pub mod resolver;
