use crate::{assert_fixed_hasher, assert_own_functions, sorted, Labeled, NamedHasher};
use bevy_platform::{
    collections::{hash_map::Entry, HashMap},
    hash::PassHash,
};

type Map = HashMap<&'static str, i32>;

fn numbers() -> Map {
    HashMap::from([("one", 1), ("two", 2), ("three", 3)])
}

/// The entries of [`numbers`], in the order of their keys.
const SORTED: [(&str, i32); 3] = [("one", 1), ("three", 3), ("two", 2)];

#[test]
fn has_functions_of_its_own() {
    type Map = HashMap<u8, i8>;
    type Filter = fn(&u8, &mut i8) -> bool;
    assert_own_functions! {
        Map: hasher, capacity, keys, values, values_mut, iter, iter_mut, len, is_empty, drain,
        retain::<Filter>, extract_if::<Filter>, clear, into_keys, into_values, reserve, try_reserve,
        shrink_to_fit, shrink_to, entry, entry_ref::<u8>, get::<u8>, get_key_value::<u8>,
        get_key_value_mut::<u8>, contains_key::<u8>, get_mut::<u8>, get_disjoint_mut::<u8, 1>,
        get_disjoint_key_value_mut::<u8, 1>, insert, try_insert, remove::<u8>, remove_entry::<u8>,
        allocation_size, insert_unique_unchecked, get_disjoint_unchecked_mut::<u8, 1>,
        get_disjoint_key_value_unchecked_mut::<u8, 1>,
    }
}

#[test]
fn constructors_use_hasher_and_capacity() {
    let map = Map::new();
    assert_fixed_hasher(map.hasher());
    assert_eq!((map.len(), map.capacity()), (0, 0));
    assert_eq!(Map::default().capacity(), 0);

    let map = Map::with_capacity(100);
    assert_fixed_hasher(map.hasher());
    assert!(map.is_empty() && map.capacity() >= 100);

    let map = HashMap::<u8, u8, _>::with_hasher(NamedHasher("mine"));
    assert_eq!(map.hasher(), &NamedHasher("mine"));
    assert_eq!(map.capacity(), 0);

    let map = HashMap::<u8, u8, _>::with_capacity_and_hasher(100, NamedHasher("mine"));
    assert_eq!(map.hasher(), &NamedHasher("mine"));
    assert!(map.capacity() >= 100);
}

#[test]
fn equal_maps_have_the_same_order() {
    let squares = || (0..100).map(|number| (number, number * number));
    let first: HashMap<_, _> = squares().collect();
    let second: HashMap<_, _> = squares().collect();
    assert!(first.iter().eq(second.iter()));
}

#[test]
fn converts_from_and_to_other_types() {
    // As with an array of the standard library's map, the last value for a key wins.
    let map = HashMap::from([("one", 0), ("two", 2), ("one", 1)]);
    assert_eq!(sorted(map), [("one", 1), ("two", 2)]);

    let map: Map = SORTED.into_iter().collect();
    assert_eq!(map, numbers());
    let inner: hashbrown::HashMap<_, _, _> = map.into();
    assert_eq!(inner.len(), 3);
    let map: Map = inner.into();
    assert_eq!(sorted(map.into_inner()), SORTED);
}

#[test]
fn dereferences_to_the_map_inside() {
    let mut map = numbers();
    let inner: &mut hashbrown::HashMap<_, _, _> = &mut map;
    inner.insert("four", 4);
    let inner: &hashbrown::HashMap<_, _, _> = &map;
    assert_eq!(inner.get("four"), Some(&4));
}

#[test]
fn iterators_visit_everything() {
    let map = numbers();
    assert_eq!(sorted(map.keys().copied()), ["one", "three", "two"]);
    assert_eq!(sorted(map.values().copied()), [1, 2, 3]);
    assert_eq!(
        sorted(map.iter().map(|(key, value)| (*key, *value))),
        SORTED
    );
    assert_eq!(sorted((&map).into_iter().map(|(k, v)| (*k, *v))), SORTED);

    assert_eq!(sorted(map.clone().into_keys()), ["one", "three", "two"]);
    assert_eq!(sorted(map.clone().into_values()), [1, 2, 3]);
    assert_eq!(sorted(map), SORTED);
}

#[test]
fn iterators_can_change_the_values() {
    let mut map = numbers();
    for (_, value) in map.iter_mut() {
        *value *= 2;
    }
    assert_eq!(sorted(map.values().copied()), [2, 4, 6]);
    for value in map.values_mut() {
        *value += 1;
    }
    assert_eq!(sorted(map.values().copied()), [3, 5, 7]);
    for (key, value) in &mut map {
        *value = key.len() as i32;
    }
    assert_eq!(sorted(map), [("one", 3), ("three", 5), ("two", 3)]);
}

#[test]
fn removing_everything_keeps_the_memory() {
    let mut map = numbers();
    let capacity = map.capacity();
    assert_eq!(sorted(map.drain()), SORTED);
    assert_eq!((map.len(), map.capacity()), (0, capacity));

    map.insert("four", 4);
    map.clear();
    assert_eq!((map.len(), map.capacity()), (0, capacity));
}

#[test]
fn filters_keep_or_take_entries() {
    let mut map = numbers();
    map.retain(|key, value| {
        *value *= 10;
        *key != "one"
    });
    assert_eq!(sorted(map.iter()), [(&"three", &30), (&"two", &20)]);

    let taken: Vec<_> = map.extract_if(|_, value| *value == 20).collect();
    assert_eq!(taken, [("two", 20)]);
    assert_eq!(sorted(map), [("three", 30)]);
}

#[test]
fn lookups_find_key_and_value() {
    let mut map = HashMap::from([(Labeled(1, "stored"), 10)]);
    let known = Labeled(1, "asked");
    let unknown = Labeled(2, "asked");

    assert!(map.contains_key(&known) && !map.contains_key(&unknown));
    assert_eq!((map.get(&known), map.get(&unknown)), (Some(&10), None));
    assert_eq!(map[&known], 10);

    let (key, value) = map.get_key_value(&known).unwrap();
    assert_eq!((key.1, *value), ("stored", 10));
    assert!(map.get_key_value(&unknown).is_none());

    *map.get_mut(&known).unwrap() += 1;
    assert!(map.get_mut(&unknown).is_none());
    let (key, value) = map.get_key_value_mut(&known).unwrap();
    *value += 1;
    assert_eq!((key.1, *value), ("stored", 12));
    assert!(map.get_key_value_mut(&unknown).is_none());
}

#[test]
fn disjoint_lookups_return_values_in_the_order_of_the_keys() {
    let mut map = numbers();
    let [two, none, one] = map.get_disjoint_mut(["two", "none", "one"]);
    core::mem::swap(two.unwrap(), one.unwrap());
    assert_eq!(none, None);

    let found = map.get_disjoint_key_value_mut(["one", "none", "two"]);
    assert_eq!(
        found,
        [Some((&"one", &mut 2)), None, Some((&"two", &mut 1))]
    );
}

#[test]
#[should_panic(expected = "duplicate keys found")]
fn disjoint_lookup_refuses_the_same_key_twice() {
    numbers().get_disjoint_mut(["one", "one"]);
}

#[test]
#[should_panic(expected = "duplicate keys found")]
fn disjoint_lookup_with_keys_refuses_the_same_key_twice() {
    numbers().get_disjoint_key_value_mut(["one", "one"]);
}

#[test]
#[expect(unsafe_code, reason = "The functions are unsafe.")]
fn unchecked_functions_work_like_the_checked_ones() {
    let mut map = numbers();
    // SAFETY: The map has no such key.
    let (key, value) = unsafe { map.insert_unique_unchecked("four", 0) };
    *value = 4;
    assert_eq!(*key, "four");

    // SAFETY: The keys are different.
    let found = unsafe { map.get_disjoint_unchecked_mut(["four", "none", "one"]) };
    assert_eq!(found, [Some(&mut 4), None, Some(&mut 1)]);
    // SAFETY: The keys are different.
    let found = unsafe { map.get_disjoint_key_value_unchecked_mut(["none", "four"]) };
    assert_eq!(found, [None, Some((&"four", &mut 4))]);
}

#[test]
fn insertions_replace_or_refuse() {
    let mut map = HashMap::new();
    assert_eq!(map.insert("one", 1), None);
    assert_eq!(map.insert("one", 2), Some(1));

    let error = map.try_insert("one", 3).unwrap_err();
    assert_eq!((error.entry.get(), error.value), (&2, 3));
    *map.try_insert("two", 4).unwrap() += 1;
    assert_eq!(sorted(map), [("one", 2), ("two", 5)]);
}

#[test]
fn removals_return_what_was_stored() {
    let mut map = HashMap::from([(Labeled(1, "stored"), 10), (Labeled(2, "stored"), 20)]);
    assert_eq!(map.remove(&Labeled(1, "asked")), Some(10));
    assert_eq!(map.remove(&Labeled(1, "asked")), None);
    let (key, value) = map.remove_entry(&Labeled(2, "asked")).unwrap();
    assert_eq!((key.1, value), ("stored", 20));
    assert!(map.is_empty());
}

#[test]
fn entries_lead_to_their_key() {
    let mut map: HashMap<String, i32> = HashMap::new();
    *map.entry("one".to_owned()).or_insert(1) += 1;
    *map.entry_ref("one").or_insert(5) += 1;
    *map.entry_ref("two").or_insert(5) += 1;
    assert_eq!((map["one"], map["two"]), (3, 6));
    assert!(matches!(map.entry("one".to_owned()), Entry::Occupied(_)));
}

#[test]
fn capacity_grows_and_shrinks() {
    let mut map = numbers();
    assert_eq!(Map::new().allocation_size(), 0);
    map.reserve(100);
    let reserved = map.capacity();
    assert!(reserved >= 103);
    assert!(map.allocation_size() >= 103 * size_of::<(&str, i32)>());

    map.shrink_to(50);
    let shrunk = map.capacity();
    assert!((50..reserved).contains(&shrunk));
    map.shrink_to_fit();
    assert!((3..50).contains(&map.capacity()));

    assert!(map.try_reserve(usize::MAX).is_err());
    assert!(map.try_reserve(200).is_ok());
    assert!(map.capacity() >= 203);
    assert_eq!(sorted(map), SORTED);
}

#[test]
fn clones_are_equal_and_independent() {
    let map = numbers();
    let mut clone = map.clone();
    assert_eq!(clone, map);
    clone.insert("one", 5);
    assert_ne!(clone, map);
    assert_eq!(map["one"], 1);

    clone.clone_from(&map);
    assert_eq!(clone, map);
}

#[test]
fn extends_with_values_and_references() {
    let mut map = HashMap::<_, _, PassHash>::default();
    map.extend([(1_u64, 10), (2, 20)]);
    map.extend([(&2, &21), (&3, &30)]);
    assert_eq!(sorted(map), [(1, 10), (2, 21), (3, 30)]);
}

#[test]
fn debug_text_shows_the_entries() {
    let map = HashMap::from([("one", 1)]);
    assert_eq!(format!("{map:?}"), r#"{"one": 1}"#);
}
