use crate::{panics, wait_for_all, THREADS};
use bevy_platform::sync::Once;
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, Once as StdOnce,
    },
    thread,
};

#[test]
fn runs_only_the_first_closure() {
    let once = Once::new();
    assert!(!once.is_completed());
    once.call_once(|| assert!(!once.is_completed()));
    assert!(once.is_completed());

    once.call_once(|| panic!("ran twice"));
    once.call_once_force(|_| panic!("ran twice"));
}

#[test]
fn call_once_force_finds_a_new_once_unpoisoned() {
    let once = Once::new();
    let poisoned = Cell::new(None);
    once.call_once_force(|state| poisoned.set(Some(state.is_poisoned())));
    assert_eq!(poisoned.get(), Some(false));
    assert!(once.is_completed());
}

#[test]
fn other_threads_wait_for_the_first() {
    static ONCE: Once = Once::new();
    let runs = AtomicUsize::new(0);
    let calls = AtomicUsize::new(0);

    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                calls.fetch_add(1, Ordering::Relaxed);
                ONCE.call_once(|| {
                    wait_for_all(&calls);
                    runs.fetch_add(1, Ordering::Relaxed);
                });
                assert_eq!(runs.load(Ordering::Relaxed), 1);
            });
        }
    });
}

/// The standard library says that a panic "will poison this `Once` instance, causing all future
/// invocations of `call_once` to also panic".
#[test]
fn a_panic_poisons_for_call_once() {
    let once = Once::new();
    assert!(panics(|| once.call_once(|| panic!("while initializing"))));
    assert!(!once.is_completed());

    let ran = Cell::new(false);
    for _ in 0..2 {
        assert!(panics(|| once.call_once(|| ran.set(true))));
    }
    assert!(!ran.get());
    assert!(!once.is_completed());
}

/// The standard library says: "If the first call to `call_once_force` succeeds, all future calls
/// to `call_once` and `call_once_force` will be no-ops."
#[test]
fn call_once_force_ignores_an_earlier_panic() {
    let once = Once::new();
    assert!(panics(|| once.call_once(|| panic!("while initializing"))));

    let seen = Mutex::new(Vec::new());
    let force = |fail: bool| {
        once.call_once_force(|state| {
            seen.lock().unwrap().push(state.is_poisoned());
            assert_eq!(format!("{state:?}"), "OnceState { poisoned: true }");
            assert!(!fail, "while initializing again");
        });
    };
    // A closure that fails again leaves it poisoned.
    assert!(panics(|| force(true)));
    assert!(!once.is_completed());
    force(false);
    assert!(once.is_completed());
    assert_eq!(*seen.lock().unwrap(), [true, true]);

    once.call_once(|| panic!("already done"));
    once.call_once_force(|_| panic!("already done"));
}

#[test]
fn debug_texts_are_those_of_std() {
    let once = Once::new();
    let expected = StdOnce::new();
    assert_eq!(format!("{once:?}"), format!("{expected:?}"));

    let text = Mutex::new(String::new());
    once.call_once_force(|state| *text.lock().unwrap() = format!("{state:?}"));
    expected.call_once_force(|state| assert_eq!(*text.lock().unwrap(), format!("{state:?}")));
}
