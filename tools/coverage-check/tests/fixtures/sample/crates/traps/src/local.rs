//! Items in a function that not all builds of a run have.

use crate::{log, same};

/// Only the crate's own tests have the module and the impl, and none calls what
/// is in them.
pub fn with_items() -> usize {
    same({
        #[cfg(any(test, feature = "remote"))]
        pub mod local {
            pub fn never() -> usize {
                crate::log("never")
            }
        }
        #[cfg(any(test, feature = "remote"))]
        impl crate::silent::Nothing {
            pub fn never() -> usize {
                log("never")
            }
        }
        log("any")
    })
}
