//! Objects that another object keeps alive, each held once.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;

/// Shared objects, by address. An address stays an object's own for as long
/// as the object is kept here.
#[derive(Debug)]
pub(crate) struct Kept<T>(BTreeMap<usize, Arc<T>>);

impl<T> Kept<T> {
    /// Keeps `object`, unless it is kept already.
    pub(crate) fn keep(&mut self, object: &Arc<T>) {
        self.0
            .entry(Arc::as_ptr(object).addr())
            .or_insert_with(|| object.clone());
    }

    /// The objects kept, in no particular order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Arc<T>> {
        self.0.values()
    }
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;

    use super::Kept;

    #[test]
    fn keeps_each_object_once() {
        let (first, second) = (Arc::new(1), Arc::new(1));
        let mut kept = Kept::default();
        for object in [&first, &second, &first, &second] {
            kept.keep(object);
        }
        assert_eq!(kept.iter().count(), 2, "equal objects are still two");
        assert_eq!(Arc::strong_count(&first), 2);
        drop(kept);
        assert_eq!(Arc::strong_count(&first), 1);
    }
}
