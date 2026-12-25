//! Why a ray tracing pipeline, table or trace was refused.

/// A ray tracing request the device or the rules refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RayTracingError {
    /// `VK_KHR_ray_tracing_pipeline` or its feature isn't enabled.
    #[error("ray tracing pipelines aren't enabled")]
    NotEnabled,
    /// The request breaks a rule of the API.
    #[error("invalid ray tracing request: {0}")]
    Invalid(&'static str),
    /// A value is past the device's limit.
    #[error("{what} is {value}, past the device's limit of {max}")]
    Limit {
        /// What the value is.
        what: &'static str,
        /// The value.
        value: u64,
        /// The device's limit.
        max: u64,
    },
    /// An address or offset is off its alignment.
    #[error("{what} is {value:#x}, not a multiple of {alignment}")]
    Unaligned {
        /// What the value is.
        what: &'static str,
        /// The value.
        value: u64,
        /// The alignment it needs.
        alignment: u64,
    },
}
