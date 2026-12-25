//! Functions in the arguments of macros that say nothing about conditions.

/// Passes its code through.
macro_rules! pass {
    ($($code:tt)*) => { $($code)* };
}

/// Turns its code into text, as the real `quote!` turns it into tokens.
macro_rules! quote {
    ($($code:tt)*) => { stringify!($($code)*) };
}

/// A macro inside a function.
pub fn outer() -> u32 {
    pass! {
        fn inner() -> u32 {
            1
        }
        #[cfg(windows)]
        fn never() -> u32 {
            2
        }
    }
    inner()
}

/// A macro inside a trait.
pub trait Greets {
    pass! {
        /// Compiled.
        fn greet(&self) -> u32 {
            2
        }
        /// Not compiled.
        #[cfg(windows)]
        fn wave(&self) -> u32 {
            3
        }
    }
}

/// Something that greets.
pub struct Greeter;

impl Greets for Greeter {}

pass! {
    /// Returns a function, so that `fn` occurs twice before the body.
    #[cfg(windows)]
    pub fn callback() -> fn(u32) -> u32 {
        u32::count_ones
    }
}

/// The function in here is only text.
pub fn template() -> &'static str {
    quote! {
        fn generated() -> u32 {
            4
        }
    }
}
