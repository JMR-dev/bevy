//! Depends on a condition that its build script sets.

fn same(value: usize) -> usize {
    value
}

/// The first line is compiled here.
pub fn value() -> usize {
    same({
        #[cfg(special)]
        same(1);
        same(2)
    })
}

#[test]
fn has_a_value() {
    assert_eq!(value(), 2);
}

/// Counts as covered wherever it is called.
#[macro_export]
macro_rules! pick {
    ($which:expr) => {
        match $which {
            true => 1,
            false => 2,
        }
    };
}
