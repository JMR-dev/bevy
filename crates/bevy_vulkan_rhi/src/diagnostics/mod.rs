//! Diagnostics: active tools, private data, markers and checkpoints that
//! locate GPU work after a crash, device fault reports, and the
//! validation layer's cache.

#[cfg(test)]
#[expect(unsafe_code, reason = "attaches private data to handles")]
mod device_tests;
#[expect(unsafe_code, reason = "reads fault reports and queue checkpoints")]
mod fault;
#[cfg(test)]
mod fault_tests;
#[expect(unsafe_code, reason = "creates and uses private data slots")]
mod private_data;
#[expect(unsafe_code, reason = "queries tool properties")]
mod tools;
#[cfg(test)]
mod tools_tests;

pub use self::fault::{
    fault_report, is_device_lost, queue_checkpoints, Checkpoint, FaultAddress, FaultReport,
    VendorFault,
};
pub use self::private_data::PrivateDataSlot;
pub use self::tools::{active_tools, ToolInfo};

/// Why a diagnostics operation was refused.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticsError {
    /// A feature the operation needs is off.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// An extension the operation needs is off.
    #[error("this needs {0}")]
    NeedsExtension(&'static str),
    /// Breaks a rule of the operation.
    #[error("{0}")]
    Invalid(&'static str),
}
