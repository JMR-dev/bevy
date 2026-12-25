//! Macros whose code a report counts where they are called.

use crate::log;

macro_rules! pick {
    ($which:expr) => {
        if $which {
            log("first")
        } else {
            log("never")
        }
    };
}

macro_rules! conditional {
    () => {
        #[cfg(windows)]
        log("removed");
    };
}

/// Reports have the lines of the function, so this needs no note.
macro_rules! function {
    ($name:ident) => {
        pub fn $name(which: bool) -> usize {
            if which { log("first") } else { 0 }
        }
    };
}

/// Neither does code without branches.
macro_rules! straight {
    ($($text:literal)?) => {
        log(concat!("any", $($text)?))
    };
}

function!(measured);

/// Uses one branch of the first macro.
pub fn picked() -> usize {
    conditional!();
    straight!();
    pick!(true)
}

#[cfg(test)]
macro_rules! for_tests {
    ($which:expr) => {
        if $which { 1 } else { 2 }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn picks_one() {
        assert_eq!(super::picked(), 5);
        assert_eq!(super::measured(true), 5);
        assert_eq!(for_tests!(true), 1);
    }
}
