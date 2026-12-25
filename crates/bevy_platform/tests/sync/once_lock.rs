use crate::{panics, wait_for_all, THREADS};
use alloc::rc::Rc;
use bevy_platform::sync::OnceLock;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock as StdOnceLock,
    },
    thread,
};

#[test]
fn keeps_the_first_value() {
    let mut cell = OnceLock::new();
    assert_eq!(cell.get(), None);
    assert_eq!(cell.get_mut(), None);

    assert_eq!(cell.set(1), Ok(()));
    assert_eq!(cell.set(2), Err(2));
    assert_eq!(cell.get_or_init(|| panic!("already set")), &1);
    assert_eq!(cell.get(), Some(&1));

    *cell.get_mut().unwrap() = 3;
    assert_eq!(cell.into_inner(), Some(3));
}

#[test]
fn can_be_used_again_after_taking_the_value() {
    let mut cell = OnceLock::new();
    assert_eq!(cell.take(), None);
    assert_eq!(cell.get_or_init(|| 1), &1);
    assert_eq!(cell.take(), Some(1));
    assert_eq!(cell.get(), None);
    assert_eq!(cell.get_or_init(|| 2), &2);

    assert_eq!(OnceLock::<u8>::default().into_inner(), None);
}

#[test]
fn drops_each_value_once() {
    let value = Rc::new(());
    let mut cell = OnceLock::from(value.clone());
    assert_eq!(Rc::strong_count(&value), 2);

    // The refused value comes back, and is dropped here.
    assert!(cell.set(value.clone()).is_err());
    assert_eq!(Rc::strong_count(&value), 2);

    drop(cell.take());
    assert_eq!(Rc::strong_count(&value), 1);

    assert!(cell.set(value.clone()).is_ok());
    drop(cell);
    assert_eq!(Rc::strong_count(&value), 1);
}

#[test]
fn threads_agree_on_one_value() {
    static CELL: OnceLock<usize> = OnceLock::new();
    let runs = AtomicUsize::new(0);
    let calls = AtomicUsize::new(0);

    let seen: Vec<_> = thread::scope(|scope| {
        let (runs, calls) = (&runs, &calls);
        let start = |number| {
            scope.spawn(move || {
                calls.fetch_add(1, Ordering::Relaxed);
                *CELL.get_or_init(|| {
                    runs.fetch_add(1, Ordering::Relaxed);
                    wait_for_all(calls);
                    number
                })
            })
        };
        let threads: Vec<_> = (0..THREADS).map(start).collect();
        threads.into_iter().map(|it| it.join().unwrap()).collect()
    });

    assert_eq!(runs.into_inner(), 1);
    assert_eq!(seen, [*CELL.get().unwrap(); THREADS]);
}

/// The standard library says: "Unlike `Mutex`, `OnceLock` is never poisoned on panic."
#[test]
fn stays_empty_after_a_panic() {
    let cell = OnceLock::new();
    let fail = || panic!("while initializing");
    assert!(panics(|| _ = cell.get_or_init(fail)));
    assert_eq!(cell.get(), None);
    assert_eq!(cell.get_or_init(|| 1), &1);

    let cell = OnceLock::new();
    assert!(panics(|| _ = cell.get_or_init(fail)));
    assert_eq!(cell.set(2), Ok(()));
    assert_eq!(cell.get(), Some(&2));
}

#[test]
fn compares_and_clones_what_it_holds() {
    let one = OnceLock::from(1);
    assert!(one == OnceLock::from(1));
    assert!(one != OnceLock::from(2));
    assert!(one != OnceLock::new());

    let mut clone = one.clone();
    *clone.get_mut().unwrap() = 2;
    assert_eq!((one.get(), clone.get()), (Some(&1), Some(&2)));
    assert_eq!(OnceLock::<u8>::new().clone().get(), None);
}

#[test]
fn debug_text_is_that_of_std() {
    let cell = OnceLock::new();
    let expected = StdOnceLock::new();
    assert_eq!(format!("{cell:?}"), format!("{expected:?}"));
    cell.set("a").unwrap();
    expected.set("a").unwrap();
    assert_eq!(format!("{cell:?}"), format!("{expected:?}"));
}
