//! Tests that each function of [`HashMap`] and [`HashSet`] reaches the right one of [`hashbrown`],
//! whose own behavior isn't tested here.
//!
//! [`HashMap`]: bevy_platform::collections::HashMap
//! [`HashSet`]: bevy_platform::collections::HashSet

#![cfg(feature = "alloc")]

mod hash_map;
mod hash_set;
#[cfg(feature = "rayon")]
mod parallel;
#[cfg(feature = "serialize")]
mod serialize;

use bevy_platform::hash::FixedHasher;
use core::hash::{BuildHasher, Hash, Hasher};

/// Equal to every other with the same number, so that tests can tell which of two equal values a
/// collection keeps.
#[derive(Clone, Copy, Debug)]
struct Labeled(u32, &'static str);

impl PartialEq for Labeled {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Labeled {}

impl Hash for Labeled {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// Builds the same hashers as [`FixedHasher`], but can be recognized.
#[derive(Clone, Debug, PartialEq)]
struct NamedHasher(&'static str);

impl BuildHasher for NamedHasher {
    type Hasher = <FixedHasher as BuildHasher>::Hasher;

    fn build_hasher(&self) -> Self::Hasher {
        FixedHasher.build_hasher()
    }
}

/// The order of hash collections is arbitrary.
fn sorted<T: Ord>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut items: Vec<_> = items.into_iter().collect();
    items.sort_unstable();
    items
}

/// Accepts only the hasher that Bevy uses by default.
fn assert_fixed_hasher(_: &FixedHasher) {}

/// Compiles only if the type has all of these functions itself. A call such as `map.keys()` would
/// also find those of `hashbrown`, to which the collections dereference.
macro_rules! assert_own_functions {
    ($type:ident: $($name:ident $(::<$($argument:tt),+>)?),+ $(,)?) => {
        $( let _ = $type::$name $(::<$($argument),+>)?; )+
    };
}
use assert_own_functions;
