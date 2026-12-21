//! Descriptor set layouts, pipeline layouts, pools and sets.

#[expect(unsafe_code, reason = "queries descriptor limits")]
mod features;
#[expect(unsafe_code, reason = "creates and destroys set layouts")]
mod layout;
mod layout_desc;
#[cfg(test)]
mod layout_tests;
#[expect(unsafe_code, reason = "creates and destroys pipeline layouts")]
mod pipeline_layout;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits command lists")]
mod pipeline_layout_tests;
mod push_constants;
#[cfg(test)]
mod push_constants_tests;

pub use self::features::descriptor_features;
pub use self::layout::{SetLayout, SetLayoutCache};
pub use self::layout_desc::{
    check, BindingDesc, DescriptorFeatures, PoolSizes, SetLayoutDesc, SetLayoutKey,
};
pub use self::pipeline_layout::PipelineLayout;
pub use self::push_constants::{check_push, check_ranges};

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
