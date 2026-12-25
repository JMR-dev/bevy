//! Tests for [`bevy_platform::cell`].

#![expect(unsafe_code, reason = "`SyncUnsafeCell` only gives out raw pointers.")]

use bevy_platform::cell::{SyncCell, SyncUnsafeCell};
use std::{cell::Cell, thread};

fn assert_sync<T: ?Sized + Sync>(_: &T) {}

#[test]
fn sync_cell_gives_access_to_its_value() {
    let mut cell = SyncCell::new(1);
    *cell.get() += 1;
    assert_eq!(*cell.read(), 2);
    assert_eq!(SyncCell::to_inner(cell), 2);
}

#[test]
fn sync_cell_wraps_a_reference_in_place() {
    let mut values = [1, 2, 3];
    let cell: &mut SyncCell<[i32]> = SyncCell::from_mut(&mut values);
    cell.get()[1] = 5;
    assert_eq!(cell.read(), [1, 5, 3]);
    assert_eq!(values, [1, 5, 3]);
}

#[test]
fn sync_cell_shares_what_is_not_sync() {
    // Other threads can hold a reference to the cell, but not reach the value.
    let mut cell = SyncCell::new(Cell::new(1));
    assert_sync(&cell);
    thread::scope(|scope| {
        scope.spawn(|| cell.get().set(2));
    });
    assert_eq!(cell.get().get(), 2);
}

#[test]
fn sync_unsafe_cell_gives_access_to_its_owner() {
    let mut cell = SyncUnsafeCell::new(1);
    *cell.get_mut() += 1;
    assert_eq!(cell.into_inner(), 2);

    assert_eq!(SyncUnsafeCell::from(3).into_inner(), 3);
    assert_eq!(SyncUnsafeCell::<Option<u8>>::default().into_inner(), None);
}

#[test]
fn sync_unsafe_cell_points_to_its_value() {
    let mut cell = SyncUnsafeCell::new([1, 2]);
    let shared = &cell;
    let raw = SyncUnsafeCell::raw_get(&raw const cell);
    assert_eq!(shared.get(), raw);
    // SAFETY: Nothing else uses the value during the accesses.
    unsafe {
        (*shared.get())[0] = 3;
        (*raw)[1] = 4;
    }
    assert_eq!(*cell.get_mut(), [3, 4]);
}

#[test]
fn sync_unsafe_cell_splits_a_slice_between_threads() {
    let mut values = [1, 2, 3, 4];
    let whole: &SyncUnsafeCell<[i32]> = SyncUnsafeCell::from_mut(&mut values);
    assert_sync(whole);
    let cells = whole.as_slice_of_cells();
    assert_eq!(cells.len(), 4);

    thread::scope(|scope| {
        for cell in cells {
            // SAFETY: Each thread has an element of its own.
            scope.spawn(|| unsafe { *cell.get() *= 10 });
        }
    });
    assert_eq!(values, [10, 20, 30, 40]);
}
