//! Code that one run compiles with the crate's tests, but not without them.

use crate::log;

/// Where something comes from.
pub enum Source {
    /// Here.
    Local,
    /// Another computer.
    #[cfg(any(test, feature = "remote"))]
    Remote(u16),
}

/// No test uses the second arm.
pub fn port(source: Source) -> u16 {
    match source {
        Source::Local => 0,
        #[cfg(any(test, feature = "remote"))]
        Source::Remote(port) => {
            log("remote");
            port
        }
    }
}
