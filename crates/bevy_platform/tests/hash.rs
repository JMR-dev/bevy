//! Tests for [`bevy_platform::hash`].

use bevy_platform::hash::{
    fixed_hash_one, FixedHasher, FixedState, Hashed, NoOpHash, PassHash, PassHasher,
};
use core::{
    cell::Cell,
    hash::{BuildHasher, Hash, Hasher},
};

/// Counts how often it is compared, and has a hash that says nothing about its number.
#[derive(Clone, Debug)]
struct Counting<'a> {
    number: u32,
    hash: u64,
    comparisons: &'a Cell<u32>,
}

impl Hash for Counting<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

impl PartialEq for Counting<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.comparisons.update(|count| count + 1);
        self.number == other.number
    }
}

/// Another seed would change the order of every map, and with it what depends on that order.
#[test]
fn fixed_hasher_keeps_its_seed() {
    let expected = FixedState::with_seed(0x95EE_04C4_0326_B278);
    for value in ["", "a", "bevy"] {
        assert_eq!(FixedHasher.hash_one(value), expected.hash_one(value));
        assert_eq!(fixed_hash_one(value), expected.hash_one(value));
    }
    assert_ne!(fixed_hash_one("a"), fixed_hash_one("b"));
}

#[test]
fn hashed_remembers_the_hash() {
    let hashed: Hashed<&str> = Hashed::new("bevy");
    assert_eq!(hashed.hash(), FixedHasher.hash_one("bevy"));
    assert_eq!(*hashed, "bevy");

    // The hash of a number with `PassHash` is the number.
    let mut hashed = Hashed::<u64, PassHash>::from(7);
    assert_eq!((hashed.hash(), *hashed), (7, 7));
    hashed.mutate(|value| *value += 1);
    assert_eq!((hashed.hash(), *hashed), (8, 8));
    assert_eq!(format!("{hashed:?}"), "Hashed { hash: 8, value: 8 }");
}

#[test]
fn hashed_passes_on_its_hash_only() {
    let hashed: Hashed<&str> = Hashed::new("bevy");
    assert_eq!(PassHash.hash_one(hashed), hashed.hash());
    assert_eq!(NoOpHash.hash_one(hashed), hashed.hash());
}

#[test]
fn hashed_compares_values_only_if_the_hashes_match() {
    let comparisons = Cell::new(0);
    let hashed = |number, hash| {
        Hashed::<_, PassHash>::new(Counting {
            number,
            hash,
            comparisons: &comparisons,
        })
    };
    let first = hashed(1, 10);

    assert!(first != hashed(1, 20));
    assert_eq!(comparisons.get(), 0);
    assert!(first != hashed(2, 10));
    assert_eq!(comparisons.get(), 1);
    assert!(first == hashed(1, 10));
    assert_eq!(comparisons.get(), 2);
}

#[test]
fn hashed_clones_without_hashing_again() {
    let comparisons = Cell::new(0);
    let hashed = Hashed::<_, PassHash>::new(Counting {
        number: 1,
        hash: 10,
        comparisons: &comparisons,
    });
    let clone = hashed.clone();
    assert_eq!(clone.hash(), 10);
    assert_eq!(clone.number, 1);
}

#[test]
fn pass_hasher_returns_the_last_number() {
    let mut hasher = PassHash.build_hasher();
    assert_eq!(hasher.finish(), 0);
    hasher.write_u64(5);
    hasher.write_u64(6);
    assert_eq!(hasher.finish(), 6);
}

#[test]
#[should_panic(expected = "can only hash u64 using PassHasher")]
fn pass_hasher_refuses_other_types() {
    PassHasher::default().write_u32(1);
}

#[test]
fn no_op_hasher_returns_the_last_number() {
    let mut hasher = NoOpHash.build_hasher();
    assert_eq!(hasher.finish(), 0);
    hasher.write_u64(5);
    hasher.write_u64(6);
    assert_eq!(hasher.finish(), 6);
}

#[test]
fn no_op_hasher_mixes_in_other_bytes() {
    let mut hasher = NoOpHash.build_hasher();
    hasher.write(&[0x12, 0x34]);
    assert_eq!(hasher.finish(), 0x1234);
    hasher.write(&[0x56]);
    assert_eq!(hasher.finish(), 0x12_3456);

    // The first of nine bytes comes back in at the other end.
    let mut hasher = NoOpHash.build_hasher();
    hasher.write(&[0x80, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(hasher.finish(), 0x81);
}
