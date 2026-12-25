//! Tests of which contents a submission replaces. A timeline here is the
//! value it has reached, or `None` if that can't be read.

use alloc::sync::Arc;
use alloc::vec::Vec;

use super::generation::{Live, LiveGenerations};

struct Named(&'static str);

type Timeline = Arc<Option<u64>>;
type Entry = Live<Option<u64>, Named>;
type Structure = LiveGenerations<Option<u64>, Named>;

fn generation(name: &'static str) -> Arc<Named> {
    Arc::new(Named(name))
}

/// A structure with `entries`, none of which replaced another.
fn structure(entries: &[Entry]) -> Structure {
    let mut live = LiveGenerations::default();
    for entry in entries {
        live.replace(&[], entry.clone());
    }
    live
}

/// What a submission on `timeline` picks.
fn pick(live: &Structure, timeline: &Timeline) -> Vec<Entry> {
    live.replaced_on(timeline, |reached| *reached)
}

fn names(entries: &[Entry]) -> Vec<(&'static str, u64)> {
    entries
        .iter()
        .map(|entry| (entry.generation.0, entry.value))
        .collect()
}

/// Every entry left, which a submission picks once all is finished.
fn left(live: &Structure) -> Vec<(&'static str, u64)> {
    names(&live.replaced_on(&Arc::new(None), |_| Some(u64::MAX)))
}

#[test]
fn a_submission_replaces_its_own_timelines_entries_finished_or_not() {
    for reached in [None, Some(0), Some(7)] {
        let own = Arc::new(reached);
        let live = structure(&[Live::new(&own, 7, generation("old"))]);
        assert_eq!(names(&pick(&live, &own)), [("old", 7)], "{reached:?}");
    }
}

#[test]
fn a_submission_replaces_another_timelines_entry_only_once_reached() {
    let own = Arc::new(Some(9));
    let cases = [
        (None, false),
        (Some(6), false),
        (Some(7), true),
        (Some(8), true),
    ];
    for (reached, replaced) in cases {
        let live = structure(&[Live::new(&Arc::new(reached), 7, generation("other"))]);
        assert_eq!(!pick(&live, &own).is_empty(), replaced, "{reached:?}");
    }
}

#[test]
fn replacing_removes_only_the_entries_picked() {
    let (own, other) = (Arc::new(Some(0)), Arc::new(Some(0)));
    // An update that names nothing shares its source's generation.
    let shared = generation("shared");
    let mut live = structure(&[
        Live::new(&own, 1, shared.clone()),
        Live::new(&other, 1, shared),
    ]);
    let replaced = pick(&live, &own);
    assert_eq!(replaced.len(), 1);
    live.replace(&replaced, Live::new(&own, 2, generation("new")));
    assert_eq!(left(&live), [("shared", 1), ("new", 2)]);
    assert_eq!(names(&pick(&live, &other)), [("shared", 1)]);
}

#[test]
fn an_entry_added_after_the_pick_stays() {
    let (own, other) = (Arc::new(Some(0)), Arc::new(Some(1)));
    let shared = generation("shared");
    let mut live = structure(&[Live::new(&other, 1, shared.clone())]);
    let by_own = pick(&live, &own);
    let by_other = pick(&live, &other);
    live.replace(&by_other, Live::new(&other, 2, shared));
    live.replace(&by_own, Live::new(&own, 1, generation("new")));
    assert_eq!(left(&live), [("shared", 2), ("new", 1)]);
}

#[test]
fn an_entry_already_gone_is_fine() {
    let (own, other) = (Arc::new(Some(1)), Arc::new(Some(1)));
    let mut live = structure(&[Live::new(&own, 1, generation("old"))]);
    let (by_own, by_other) = (pick(&live, &own), pick(&live, &other));
    live.replace(&by_other, Live::new(&other, 2, generation("other")));
    live.replace(&by_own, Live::new(&own, 2, generation("own")));
    assert_eq!(left(&live), [("other", 2), ("own", 2)]);
}
