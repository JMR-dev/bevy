use crate::{panics, THREADS};
use bevy_platform::sync::LazyLock;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

#[test]
fn initializes_once_on_first_use() {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    static VALUE: LazyLock<usize> = LazyLock::new(|| RUNS.fetch_add(1, Ordering::Relaxed) + 7);

    assert_eq!(RUNS.load(Ordering::Relaxed), 0);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| assert_eq!(*VALUE, 7));
        }
    });
    assert_eq!(LazyLock::force(&VALUE), &7);
    assert_eq!(RUNS.load(Ordering::Relaxed), 1);
}

#[test]
fn stays_poisoned_after_a_panic() {
    let value: LazyLock<u8> = LazyLock::new(|| panic!("while initializing"));
    assert!(panics(|| _ = *value));
    assert!(panics(|| _ = *value));
}
