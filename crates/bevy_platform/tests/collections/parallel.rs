//! Rayon itself only passes Miri with `-Zmiri-tree-borrows -Zmiri-ignore-leaks`.

use crate::sorted;
use bevy_platform::collections::{HashMap, HashSet};
use rayon::prelude::*;

#[test]
fn maps_are_collected_and_visited() {
    let map: HashMap<u32, u32> = (0..50).into_par_iter().map(|it| (it, it * 2)).collect();
    assert_eq!(map, (0..50).map(|it| (it, it * 2)).collect());

    assert_eq!(
        (&map).into_par_iter().map(|(_, value)| value).sum::<u32>(),
        2450
    );
    let entries: Vec<_> = map.into_par_iter().collect();
    let expected: Vec<_> = (0..50).map(|it| (it, it * 2)).collect();
    assert_eq!(sorted(entries), expected);
}

#[test]
fn maps_are_changed_and_extended() {
    let mut map = HashMap::from([(1, 10), (2, 20)]);
    (&mut map)
        .into_par_iter()
        .for_each(|(key, value)| *value += key);
    assert_eq!(map, HashMap::from([(1, 11), (2, 22)]));

    map.par_extend([(2, 0), (3, 30)]);
    assert_eq!(map, HashMap::from([(1, 11), (2, 0), (3, 30)]));
}

#[test]
fn sets_are_collected_visited_and_extended() {
    let mut set: HashSet<u32> = (0..50).into_par_iter().collect();
    assert_eq!(set, (0..50).collect());
    assert_eq!((&set).into_par_iter().sum::<u32>(), 1225);

    set.par_extend([49, 50]);
    let values: Vec<_> = set.into_par_iter().collect();
    assert_eq!(sorted(values), (0..=50).collect::<Vec<_>>());
}
