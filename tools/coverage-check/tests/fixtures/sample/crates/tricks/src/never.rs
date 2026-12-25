//! Functions for types without a value.

/// Something that can be counted.
pub trait Count {
    /// Needs a value.
    fn count(&self) -> u32;
    /// Needs a value, and has code after that.
    fn first(self) -> Option<u32>;
    /// Needs none.
    fn name() -> &'static str;
}

impl Count for ! {
    fn count(&self) -> u32 {
        *self
    }

    fn first(self) -> Option<u32> {
        None
    }

    fn name() -> &'static str {
        "never"
    }
}

#[cfg(windows)]
impl Default for ! {
    fn default() -> Self {
        panic!("there is no value")
    }
}

/// An enum without a variant.
pub enum Nothing {}

impl Nothing {
    /// Compiled, but reports leave it out.
    pub fn value(self) -> usize {
        match self {}
    }
}
