use super::*;
use crate::components::{GlobalTransform, Transform};
use bevy_ecs::prelude::*;

/// A place in the bitset.
type Place = (TableId, TableRow);

/// The places of as many entities as requested, in each of two tables. That is more than one chunk
/// holds, and not a multiple of its size.
fn two_tables(len: usize) -> [Vec<Place>; 2] {
    let mut world = World::new();
    for _ in 0..len {
        world.spawn(Transform::IDENTITY);
        world.spawn(GlobalTransform::IDENTITY);
    }
    let mut first = world.query_filtered::<Place, With<Transform>>();
    let mut second = world.query_filtered::<Place, (With<GlobalTransform>, Without<Transform>)>();
    [first.iter(&world).collect(), second.iter(&world).collect()]
}

/// The indices of the places whose bit is set.
fn set_indices(storage: &BitsetStorage, places: &[Place]) -> Vec<usize> {
    let is_set = |&(table, row): &Place| {
        // SAFETY: The tests reset both tables for all places before.
        unsafe { storage.get_unchecked(table, row) }
    };
    (0..places.len())
        .filter(|&index| is_set(&places[index]))
        .collect()
}

#[test]
fn each_row_of_each_table_has_its_own_bit() {
    let [first, second] = two_tables(200);
    let mut storage = BitsetStorage::default();
    storage.reset_table(second[0].0, second.len());
    storage.reset_table(first[0].0, first.len());
    assert!(set_indices(&storage, &first).is_empty());

    for index in [0, 63, 64, 130, 199] {
        let (table, row) = first[index];
        // SAFETY: Both tables were reset for all of their rows.
        let [before, again] = [(); 2].map(|()| unsafe { storage.set_unchecked(table, row) });
        assert_eq!([before, again], [false, true], "{index}");
    }
    assert_eq!(set_indices(&storage, &first), [0, 63, 64, 130, 199]);
    assert!(set_indices(&storage, &second).is_empty());
}

#[test]
fn a_reset_clears_one_table() {
    let [first, second] = two_tables(200);
    let mut storage = BitsetStorage::default();
    for places in [&first, &second] {
        storage.reset_table(places[0].0, places.len());
        for &(table, row) in places {
            // SAFETY: The table was reset for all of its rows.
            unsafe { storage.set_unchecked(table, row) };
        }
    }
    // The memory is used again, for fewer rows at first and then for all.
    storage.reset_table(first[0].0, 100);
    assert!(set_indices(&storage, &first[..100]).is_empty());
    storage.reset_table(first[0].0, first.len());
    assert!(set_indices(&storage, &first).is_empty());
    assert_eq!(set_indices(&storage, &second).len(), second.len());
}

#[test]
fn a_new_chunk_is_empty() {
    let [places, _] = two_tables(BITS);
    let chunk = BitsetChunk::zeroed();
    assert!(places.iter().all(|&(_, row)| !chunk.get(row)));
}
