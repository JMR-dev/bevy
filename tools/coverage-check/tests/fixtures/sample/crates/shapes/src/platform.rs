//! Conditional code in macros, and code that can't run at all.

use crate::limits::HasArea;
use std::sync::LazyLock;

/// Arms of which one is compiled, in a statement and as a value.
pub fn canvas_title() -> String {
    cfg_select! {
        target_arch = "wasm32" => {
            let mut title = String::from("canvas");
        }
        _ => {
            let mut title = String::from("window");
        }
    }
    let end = cfg_select! {
        windows => {
            title.len() + 1
        }
        _ => {
            title.len()
        }
    };
    title.truncate(end);
    title
}

/// Arms without anything to run.
pub fn import() -> u32 {
    cfg_select! {
        windows => {}
        _ => {
            use crate::limits::MOST_SIDES as SIDES;
        }
    }
    SIDES
}

/// Compiled, but reports leave it out: there is no value to call it with.
impl HasArea for ! {
    fn area(&self) -> f32 {
        *self
    }
}

/// A closure outside of all functions, with conditional code inside.
pub static TITLE: LazyLock<String> = LazyLock::new(|| {
    #[cfg(windows)]
    {
        canvas_title() + " on Windows"
    }
    #[cfg(not(windows))]
    {
        canvas_title()
    }
});

/// A closure that isn't compiled.
#[cfg(windows)]
pub static CLOSE_KEY: LazyLock<String> = LazyLock::new(|| String::from("Alt F4"));

/// Only the compiler runs this, so reports leave it out.
pub const SHORTCUTS: u32 = {
    #[cfg(windows)]
    let count = 2;
    #[cfg(not(windows))]
    let count = 1;
    count
};

#[cfg(test)]
mod tests {
    #[test]
    fn names_the_window() {
        assert_eq!(*super::TITLE, "window");
        assert_eq!(super::canvas_title(), "window");
        assert_eq!(super::import(), 12);
    }
}
