//! Removed code in expressions whose lines a report marks all alike.

use crate::{cfg_if, log, same};

/// With a function in the removed code.
pub fn with_function() -> usize {
    same({
        #[cfg(feature = "n1")]
        {
            fn helper() -> usize {
                log("a")
            }
            helper();
        }
        log("any")
    })
}

/// The same condition again.
pub fn elsewhere() -> usize {
    same({
        #[cfg(feature = "n1")]
        log("hidden");
        log("any")
    })
}

/// With test code in the removed code.
pub fn with_test_code() -> usize {
    same({
        #[cfg(feature = "n2")]
        {
            #[cfg(test)]
            log("t");
            log("removed");
        }
        log("any")
    })
}

/// Arms that share lines.
pub fn chosen() -> usize {
    same({
        cfg_if! {
            if #[cfg(windows)] {
                log("windows")
            } else if #[cfg(feature = "n3")] {
                log("removed")
            } else {
                log("compiled")
            }
        }
    })
}

/// Arms of a condition that has a name.
pub fn named() -> usize {
    same(crate::cfg::sound! {
        if {
            log("compiled")
        } else {
            log("removed")
        }
    })
}

/// The same without an expression around it.
pub fn named_alone() {
    crate::cfg::sound! {
        if {
            log("compiled");
        } else {
            log("removed");
        }
    }
}
