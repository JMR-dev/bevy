//! Code that made an earlier version of the tool draw wrong conclusions.

pub mod inner;
pub mod local;
pub mod long;
pub mod neighbors;
pub mod pick;
pub mod removed;
pub mod repeated;
pub mod silent;
pub mod sometimes;
pub mod spelled;

fn log(text: &str) -> usize {
    text.len()
}

fn same(value: usize) -> usize {
    value
}

/// Picks one of three blocks, like the crate of this name.
macro_rules! cfg_if {
    (if #[cfg($first:meta)] { $($one:tt)* }
     else if #[cfg($second:meta)] { $($two:tt)* }
     else { $($three:tt)* }) => {{
        #[cfg($first)]
        { $($one)* }
        #[cfg(all(not($first), $second))]
        { $($two)* }
        #[cfg(not(any($first, $second)))]
        { $($three)* }
    }};
}
pub(crate) use cfg_if;

/// A condition with a name, as in Bevy's `bevy_platform::cfg`.
pub(crate) mod cfg {
    macro_rules! sound {
        (if { $($one:tt)* } else { $($two:tt)* }) => {{ $($one)* }};
    }
    pub(crate) use sound;
}

#[cfg(test)]
mod tests {
    use crate::{inner, local, removed, repeated, silent, sometimes, spelled};

    #[test]
    fn runs_what_is_compiled() {
        assert_eq!(removed::with_function(), 3);
        assert_eq!(removed::elsewhere(), 3);
        assert_eq!(removed::with_test_code(), 3);
        assert_eq!(removed::chosen(), 8);
        assert_eq!(removed::named(), 8);
        removed::named_alone();
        assert_eq!(repeated::adds(1) + repeated::adds(2), 4);
        assert_eq!(silent::silent(), 3);
        assert_eq!(sometimes::port(sometimes::Source::Local), 0);
        assert_eq!(inner::statements(), 3);
        assert_eq!(local::with_items(), 3);
        assert_eq!(spelled::literals(), 3);
        assert_eq!(spelled::compiled(), 5);
        #[cfg(feature = "lines")]
        assert_eq!(spelled::raw(), 3);
    }

    #[test]
    #[should_panic(expected = "always")]
    fn panics() {
        silent::after_panic();
    }
}
