//! Depends on a condition that only the crate `scripted` sets for itself.

fn same(value: usize) -> usize {
    value
}

/// The first line isn't compiled here.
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
