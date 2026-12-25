use crate::{assert_fixed_hasher, assert_own_functions, sorted, Labeled, NamedHasher};
use bevy_platform::{
    collections::{hash_set::Entry, HashMap, HashSet},
    hash::PassHash,
};

#[test]
fn has_functions_of_its_own() {
    type Set = HashSet<u8>;
    type Filter = fn(&u8) -> bool;
    type Make = fn(&u8) -> u8;
    assert_own_functions! {
        Set: hasher, capacity, iter, len, is_empty, drain, retain::<Filter>, extract_if::<Filter>,
        clear, reserve, try_reserve, shrink_to_fit, shrink_to, difference, symmetric_difference,
        intersection, union, contains::<u8>, get::<u8>, get_or_insert,
        get_or_insert_with::<u8, Make>, entry, is_disjoint, is_subset, is_superset, insert,
        replace, remove::<u8>, take::<u8>, allocation_size, insert_unique_unchecked,
    }
}

#[test]
fn constructors_use_hasher_and_capacity() {
    let set = HashSet::<u8>::new();
    assert_fixed_hasher(set.hasher());
    assert_eq!((set.len(), set.capacity()), (0, 0));
    assert_eq!(HashSet::<u8>::default().capacity(), 0);

    let set = HashSet::<u8>::with_capacity(100);
    assert_fixed_hasher(set.hasher());
    assert!(set.is_empty() && set.capacity() >= 100);

    let set = HashSet::<u8, _>::with_hasher(NamedHasher("mine"));
    assert_eq!(set.hasher(), &NamedHasher("mine"));
    assert_eq!(set.capacity(), 0);

    let set = HashSet::<u8, _>::with_capacity_and_hasher(100, NamedHasher("mine"));
    assert_eq!(set.hasher(), &NamedHasher("mine"));
    assert!(set.capacity() >= 100);
}

#[test]
fn equal_sets_have_the_same_order() {
    let first: HashSet<_> = (0..100).collect();
    let second: HashSet<_> = (0..100).collect();
    assert!(first.iter().eq(second.iter()));
}

#[test]
fn converts_from_and_to_other_types() {
    let set = HashSet::from([3, 1, 2, 1]);
    assert_eq!(sorted(set), [1, 2, 3]);
    let set = HashSet::from(HashMap::from([(1, ()), (2, ())]));
    assert_eq!(sorted(set), [1, 2]);

    let set: HashSet<_> = [1, 2, 3].into_iter().collect();
    let inner: hashbrown::HashSet<_, _> = set.into();
    assert_eq!(inner.len(), 3);
    let set: HashSet<_> = inner.into();
    assert_eq!(sorted(set.into_inner()), [1, 2, 3]);
}

#[test]
fn dereferences_to_the_set_inside() {
    let mut set = HashSet::from([1]);
    let inner: &mut hashbrown::HashSet<_, _> = &mut set;
    inner.insert(2);
    let inner: &hashbrown::HashSet<_, _> = &set;
    assert_eq!(inner.get(&2), Some(&2));
}

#[test]
fn iterators_visit_everything() {
    let set = HashSet::from([1, 2, 3]);
    assert_eq!(sorted(set.iter().copied()), [1, 2, 3]);
    assert_eq!(sorted((&set).into_iter().copied()), [1, 2, 3]);
    assert_eq!(sorted(set), [1, 2, 3]);
}

#[test]
fn removing_everything_keeps_the_memory() {
    let mut set = HashSet::from([1, 2, 3]);
    let capacity = set.capacity();
    assert_eq!(sorted(set.drain()), [1, 2, 3]);
    assert_eq!((set.len(), set.capacity()), (0, capacity));

    set.insert(4);
    set.clear();
    assert_eq!((set.len(), set.capacity()), (0, capacity));
}

#[test]
fn filters_keep_or_take_values() {
    let mut set = HashSet::from([1, 2, 3, 4]);
    set.retain(|value| *value != 1);
    assert_eq!(sorted(set.iter()), [&2, &3, &4]);

    let taken = sorted(set.extract_if(|value| *value > 2));
    assert_eq!(taken, [3, 4]);
    assert_eq!(sorted(set), [2]);
}

#[test]
fn lookups_find_the_stored_value() {
    let mut set = HashSet::from([Labeled(1, "stored")]);
    let known = Labeled(1, "asked");
    let unknown = Labeled(2, "asked");

    assert!(set.contains(&known) && !set.contains(&unknown));
    assert_eq!(set.get(&known).unwrap().1, "stored");
    assert!(set.get(&unknown).is_none());

    assert!(matches!(set.entry(known), Entry::Occupied(_)));
    set.entry(unknown).insert();
    assert_eq!(set.len(), 2);
}

#[test]
fn insertions_keep_or_replace_an_equal_value() {
    let mut set = HashSet::new();
    let label = |set: &HashSet<Labeled>| set.get(&Labeled(1, "")).unwrap().1;

    assert!(set.insert(Labeled(1, "first")));
    assert!(!set.insert(Labeled(1, "second")));
    assert_eq!(label(&set), "first");
    assert_eq!(set.replace(Labeled(1, "third")).unwrap().1, "first");
    assert_eq!(label(&set), "third");
    assert!(set.replace(Labeled(2, "new")).is_none());

    assert_eq!(set.get_or_insert(Labeled(1, "fourth")).1, "third");
    assert_eq!(set.get_or_insert(Labeled(3, "new")).1, "new");
    let kept = set.get_or_insert_with(&Labeled(1, ""), |_| panic!("not needed"));
    assert_eq!(kept.1, "third");
    let made = set.get_or_insert_with(&Labeled(4, ""), |asked| Labeled(asked.0, "made"));
    assert_eq!(made.1, "made");
    assert_eq!(set.len(), 4);
}

#[test]
#[expect(unsafe_code, reason = "The function is unsafe.")]
fn unchecked_insertion_works_like_the_checked_one() {
    let mut set = HashSet::from([1]);
    // SAFETY: The set has no such value.
    let value = unsafe { set.insert_unique_unchecked(2) };
    assert_eq!(value, &2);
    assert_eq!(sorted(set), [1, 2]);
}

#[test]
fn removals_tell_what_was_stored() {
    let mut set = HashSet::from([Labeled(1, "stored"), Labeled(2, "stored")]);
    assert!(set.remove(&Labeled(1, "asked")));
    assert!(!set.remove(&Labeled(1, "asked")));
    assert_eq!(set.take(&Labeled(2, "asked")).unwrap().1, "stored");
    assert!(set.take(&Labeled(2, "asked")).is_none());
    assert!(set.is_empty());
}

#[test]
fn combines_two_sets() {
    let left = HashSet::from([1, 2, 3]);
    let right = HashSet::from([3, 4]);

    assert_eq!(sorted(left.union(&right)), [&1, &2, &3, &4]);
    assert_eq!(sorted(left.intersection(&right)), [&3]);
    assert_eq!(sorted(left.symmetric_difference(&right)), [&1, &2, &4]);
    assert_eq!(sorted(left.difference(&right)), [&1, &2]);

    assert_eq!(&left | &right, HashSet::from([1, 2, 3, 4]));
    assert_eq!(&left & &right, HashSet::from([3]));
    assert_eq!(&left ^ &right, HashSet::from([1, 2, 4]));
    assert_eq!(&left - &right, HashSet::from([1, 2]));
}

#[test]
fn combines_a_set_in_place() {
    let left = HashSet::from([1, 2, 3]);
    let right = HashSet::from([3, 4]);

    let mut set = left.clone();
    set |= &right;
    assert_eq!(set, HashSet::from([1, 2, 3, 4]));
    let mut set = left.clone();
    set &= &right;
    assert_eq!(set, HashSet::from([3]));
    let mut set = left.clone();
    set ^= &right;
    assert_eq!(set, HashSet::from([1, 2, 4]));
    let mut set = left.clone();
    set -= &right;
    assert_eq!(set, HashSet::from([1, 2]));
}

#[test]
fn compares_two_sets() {
    let all = HashSet::from([1, 2, 3]);
    let some = HashSet::from([1, 2]);
    let other = HashSet::from([4]);

    let relations = |left: &HashSet<_>, right| {
        [
            left.is_subset(right),
            left.is_superset(right),
            left.is_disjoint(right),
        ]
    };
    assert_eq!(relations(&some, &all), [true, false, false]);
    assert_eq!(relations(&all, &some), [false, true, false]);
    assert_eq!(relations(&all, &other), [false, false, true]);
}

#[test]
fn capacity_grows_and_shrinks() {
    let mut set = HashSet::from([1_u64, 2, 3]);
    assert_eq!(HashSet::<u64>::new().allocation_size(), 0);
    set.reserve(100);
    let reserved = set.capacity();
    assert!(reserved >= 103);
    assert!(set.allocation_size() >= 103 * size_of::<u64>());

    set.shrink_to(50);
    let shrunk = set.capacity();
    assert!((50..reserved).contains(&shrunk));
    set.shrink_to_fit();
    assert!((3..50).contains(&set.capacity()));

    assert!(set.try_reserve(usize::MAX).is_err());
    assert!(set.try_reserve(200).is_ok());
    assert!(set.capacity() >= 203);
    assert_eq!(sorted(set), [1, 2, 3]);
}

#[test]
fn clones_are_equal_and_independent() {
    let set = HashSet::from([1, 2]);
    let mut clone = set.clone();
    assert_eq!(clone, set);
    clone.insert(3);
    assert_ne!(clone, set);
    assert_eq!(set.len(), 2);

    clone.clone_from(&set);
    assert_eq!(clone, set);
}

#[test]
fn extends_with_values_and_references() {
    let mut set = HashSet::<_, PassHash>::default();
    set.extend([1_u64, 2]);
    set.extend([&2, &3]);
    assert_eq!(sorted(set), [1, 2, 3]);
}

#[test]
fn debug_text_shows_the_values() {
    assert_eq!(format!("{:?}", HashSet::from(["one"])), r#"{"one"}"#);
}
