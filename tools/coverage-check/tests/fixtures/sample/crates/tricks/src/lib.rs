//! Code that a report describes in a misleading way, or not at all.

pub mod arms;
pub mod macros;
pub mod never;
pub mod test_macro;
pub mod wrapped;

/// Declared twice, and one of the two is for tests only.
#[path = "shared.rs"]
pub mod shared;
#[cfg(test)]
#[path = "shared.rs"]
mod shared_again;

#[cfg(test)]
#[path = "cases.rs"]
mod checks;

/// The macros that Bevy's `bevy_platform::cfg` has, as they are off the web.
pub(crate) mod cfg {
    macro_rules! std {
        ($($code:tt)*) => { $($code)* };
    }
    macro_rules! web {
        ($($code:tt)*) => {};
    }
    pub(crate) use {std, web};
}
