//! The commands each core version and extension defines, for the coverage
//! test.

pub(crate) use crate::capabilities::feature_info::Provider;

/// The commands one core version or extension defines.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CommandSet {
    /// What defines them.
    pub(crate) provider: Provider,
    /// Their names as ash writes them, such as `cmd_draw`.
    pub(crate) commands: &'static [&'static str],
}
