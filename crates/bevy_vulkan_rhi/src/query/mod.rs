//! Query pools: occlusion, pipeline statistics, timestamps, transform
//! feedback and acceleration structure sizes, read on the host or copied
//! into buffers, plus calibrated timestamps.

mod active;
#[cfg(test)]
mod active_tests;
#[expect(unsafe_code, reason = "samples calibrated clocks")]
mod calibration;
#[cfg(test)]
#[expect(unsafe_code, reason = "resets queries and records query commands")]
mod device_tests;
mod kind;
#[cfg(test)]
mod kind_tests;
#[expect(unsafe_code, reason = "creates, resets and reads query pools")]
mod pool;

pub(crate) use self::active::{ActiveQueries, QueryId};
pub(crate) use self::calibration::CalibrationFns;
pub use self::calibration::{calibrated_timestamps, time_domains, CalibrationSource};
pub use self::kind::{check_kind, check_range, decode, QueryFeatures, QueryKind, TimestampClock};
pub use self::pool::{query_features, timestamp_clock, QueryPool};

/// Why a query operation was refused.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    /// A feature the operation needs is off.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// An extension the operation needs is off.
    #[error("this needs {0}")]
    NeedsExtension(&'static str),
    /// Queries past the pool's end.
    #[error("queries {first}..+{count} run past a pool of {size}")]
    OutOfRange {
        /// The first query.
        first: u32,
        /// How many.
        count: u32,
        /// The pool's size.
        size: u32,
    },
    /// The queue family has no timestamps.
    #[error("the command pool's queue family doesn't support timestamps")]
    NoTimestamps,
    /// A list was finished with queries still active.
    #[error("{0} queries are still active; end them before finishing the list")]
    StillActive(usize),
    /// Breaks a rule of query use.
    #[error("{0}")]
    Invalid(&'static str),
}
