//! Optional count-and-pointer arrays: an empty slice's pointer is
//! dangling, not null, so such arrays are set only when they have
//! entries. See "Empty arrays are null" in `device/workarounds.rs` for
//! the driver that needs it.

/// `slice`, or `None` when it is empty, for setting an optional array
/// only when it has entries: `if let Some(x) = non_empty(xs) { info =
/// info.xs(x) }` leaves an empty array's count 0 and its pointer null.
pub(crate) fn non_empty<T>(slice: &[T]) -> Option<&[T]> {
    (!slice.is_empty()).then_some(slice)
}

#[cfg(test)]
mod tests {
    use super::non_empty;

    #[test]
    fn an_empty_slice_is_none() {
        let empty: [u32; 0] = [];
        assert_eq!(non_empty(&empty), None);
    }

    #[test]
    fn a_slice_with_entries_is_itself() {
        let entries = [1_u32, 2, 3];
        let kept = non_empty(&entries).unwrap();
        assert!(core::ptr::eq(kept, entries.as_slice()));
    }
}
