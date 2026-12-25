//! Expressions with their condition inside of them.

use crate::{log, same};

/// Each statement but the last one is removed.
pub fn statements() -> usize {
    same({
        {
            #![cfg(windows)]
            log("removed");
        }
        match log("removed") {
            #![cfg(windows)]
            _ => {}
        }
        unsafe {
            #![cfg(windows)]
            core::hint::unreachable_unchecked()
        }
        loop {
            #![cfg(windows)]
            log("removed");
        }
        while log("removed") > 0 {
            #![cfg(windows)]
        }
        for _ in 0..log("removed") {
            #![cfg(windows)]
        }
        log("any")
    })
}
