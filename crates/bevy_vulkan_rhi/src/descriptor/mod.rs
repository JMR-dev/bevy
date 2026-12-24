//! Descriptor set layouts, pipeline layouts, pools and sets.

pub mod buffer;
mod dynamic_offsets;
#[cfg(test)]
mod dynamic_offsets_tests;
#[expect(unsafe_code, reason = "queries descriptor limits")]
mod features;
mod image_rules;
#[cfg(test)]
mod image_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets")]
mod image_write_tests;
mod known_values;
#[expect(unsafe_code, reason = "creates and destroys set layouts")]
mod layout;
mod layout_desc;
mod layout_limits;
#[cfg(test)]
mod layout_limits_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "writes sets and records pushes that are refused"
)]
mod other_device_tests;
#[expect(unsafe_code, reason = "creates and destroys pipeline layouts")]
mod pipeline_layout;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits command lists")]
mod pipeline_layout_tests;
#[expect(
    unsafe_code,
    reason = "creates, allocates from and destroys descriptor pools"
)]
mod pool;
mod pool_math;
#[cfg(test)]
mod pool_math_tests;
mod push_constants;
#[cfg(test)]
mod push_constants_tests;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "writes sets, records pushes and submits command lists"
)]
mod push_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes, updates and copies sets")]
mod records_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets")]
mod resource_write_tests;
#[expect(unsafe_code, reason = "writes and frees descriptor sets")]
mod set;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes sets and submits command lists")]
mod set_tests;
#[expect(unsafe_code, reason = "creates and destroys update templates")]
mod template;
mod write;
mod write_check;
#[cfg(test)]
mod write_check_tests;
mod write_devices;

pub(crate) use self::dynamic_offsets::check_dynamic_offsets;
pub use self::dynamic_offsets::DynamicSlot;
pub use self::features::descriptor_features;
pub use self::layout::{BufferLayout, SetLayout, SetLayoutCache};
pub use self::layout_desc::{
    check, check_pipeline_backings, BindingDesc, DescriptorFeatures, PoolSizes, SetBacking,
    SetLayoutDesc, SetLayoutKey,
};
pub use self::pipeline_layout::PipelineLayout;
pub use self::pool::DescriptorAllocator;
pub use self::push_constants::{check_push, check_ranges};
pub(crate) use self::set::same_layout;
pub use self::set::{DescriptorSet, SetCopy};
pub(crate) use self::template::push_set_layout;
pub use self::template::{DescriptorUpdateTemplate, TemplateTarget};
pub(crate) use self::write::prepare as prepare_writes;
pub use self::write::{BufferBinding, DescriptorWrite, ImageBinding};
pub use self::write_check::BufferLimits;
pub(crate) use self::write_devices::check_write_devices;

/// Why a descriptor layout, pool or set operation failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DescriptorError {
    /// Two bindings share a number.
    #[error("binding {0} appears twice")]
    DuplicateBinding(u32),
    /// The layout needs a feature or extension that isn't enabled.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// The device's support query says it can't make the layout.
    #[error("the device can't create this set layout")]
    Unsupported,
    /// A resource lacks the usage its descriptor needs.
    #[error("the resource was not created with {0}")]
    MissingUsage(&'static str),
    /// The layout breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
    /// A count is over a device limit.
    #[error("{what} is {max}, but {value} was asked for")]
    Limit {
        /// The limit's name.
        what: &'static str,
        /// What was asked for.
        value: u32,
        /// The limit.
        max: u32,
    },
}
