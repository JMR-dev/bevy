use crate::{
    PreHashMap, PreHashMapExt, TypeIdHashMap, TypeIdHashMapEntry, TypeIdHashMapExt, TypeIdIndexMap,
    TypeIdIndexMapEntry, TypeIdMapExt,
};
use alloc::{string::String, vec::Vec};
use bevy_platform::hash::Hashed;
use core::any::TypeId;

#[test]
fn a_value_is_only_made_for_a_new_key() {
    let mut map = PreHashMap::<String, u32>::default();
    let first = Hashed::new(String::from("first"));
    let second = Hashed::new(String::from("second"));

    *map.get_or_insert_with(&first, || 1) += 10;
    assert_eq!(*map.get_or_insert_with(&second, || 2), 2);
    let kept = map.get_or_insert_with(&first, || panic!("the key is there already"));
    assert_eq!(*kept, 11);

    assert_eq!(map.len(), 2);
    assert_eq!(map.get(&first), Some(&11));
    assert_eq!(map.get(&second), Some(&2));
}

/// Both traits have the same functions, but no common one that a generic test could name.
macro_rules! check_type_map {
    ($map:ty, $entry:ident) => {
        let mut map = <$map>::default();
        assert_eq!(map.insert_type::<u8>(1), None);
        assert_eq!(map.insert_type::<str>(2), None);
        assert_eq!(map.insert_type::<u8>(3), Some(1));
        assert_eq!(map.get(&TypeId::of::<u8>()), Some(&3));

        assert_eq!(map.get_type::<str>(), Some(&2));
        assert_eq!(map.get_type::<u16>(), None);
        *map.get_type_mut::<str>().unwrap() += 20;
        assert_eq!(map.get_type_mut::<u16>(), None);

        assert!(matches!(map.entry_type::<str>(), $entry::Occupied(entry) if *entry.get() == 22));
        assert!(matches!(map.entry_type::<u16>(), $entry::Vacant(_)));
        map.entry_type::<u16>().or_insert(4);

        assert_eq!(map.remove_type::<u8>(), Some(3));
        assert_eq!(map.remove_type::<u8>(), None);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&TypeId::of::<str>()), Some(&22));
        assert_eq!(map.get(&TypeId::of::<u16>()), Some(&4));
    };
}

#[test]
fn types_are_keys_of_a_hash_map() {
    check_type_map!(TypeIdHashMap<u32>, TypeIdHashMapEntry);
}

#[test]
fn types_are_keys_of_an_index_map() {
    check_type_map!(TypeIdIndexMap<u32>, TypeIdIndexMapEntry);
}

#[test]
fn removing_a_type_keeps_the_order_of_the_others() {
    let mut map = TypeIdIndexMap::default();
    map.insert_type::<u8>(1);
    map.insert_type::<u16>(2);
    map.insert_type::<u32>(3);
    map.insert_type::<u64>(4);
    map.remove_type::<u8>();
    assert_eq!(map.values().copied().collect::<Vec<_>>(), [2, 3, 4]);
}
