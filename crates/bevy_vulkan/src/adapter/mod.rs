//! Translates Bevy's `wgpu-types` descriptors into the Vulkan RHI's
//! descriptions. Pure conversions; nothing here calls Vulkan, apart from
//! [`DepthFormats::of`] reading format support.

mod binding;
#[cfg(test)]
mod binding_tests;
mod capabilities;
#[cfg(test)]
mod capabilities_tests;
mod format;
#[cfg(test)]
mod format_tests;
mod state;
#[cfg(test)]
mod state_tests;
mod usage;
#[cfg(test)]
mod usage_tests;
mod vertex;
#[cfg(test)]
mod vertex_tests;

pub use self::binding::{sampler_desc, set_layout_desc, shader_stages};
pub use self::capabilities::{naga_capabilities, ShaderSupport, ALWAYS};
pub use self::format::{index_format, texture_format, vertex_format, DepthFormats};
pub use self::state::{compare_op, graphics_state, ConvertedState, StateInput};
pub use self::usage::{buffer_usage, texture_usage};
pub use self::vertex::{immediate_range, vertex_input, ConvertedVertexInput};

/// Why a descriptor can't be translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AdapterError {
    /// The Vulkan backend doesn't support this yet.
    #[error("the Vulkan backend doesn't support {0} yet")]
    Unsupported(&'static str),
    /// The descriptor breaks a rule.
    #[error("{0}")]
    Invalid(&'static str),
}
