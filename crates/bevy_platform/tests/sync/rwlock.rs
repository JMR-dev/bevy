use crate::{panics, THREADS};
use bevy_platform::sync::{RwLock, TryLockError};
use std::{sync::RwLock as StdRwLock, thread};

#[test]
fn readers_never_see_half_a_change() {
    const ROUNDS: usize = 50;
    static PAIR: RwLock<(usize, usize)> = RwLock::new((0, 0));

    thread::scope(|scope| {
        for _ in 0..THREADS / 2 {
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    let mut pair = PAIR.write().unwrap();
                    pair.0 += 1;
                    thread::yield_now();
                    pair.1 += 1;
                }
            });
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    let pair = PAIR.read().unwrap();
                    assert_eq!(pair.0, pair.1);
                }
            });
        }
    });

    let expected = THREADS / 2 * ROUNDS;
    assert_eq!(*PAIR.read().unwrap(), (expected, expected));
}

#[test]
fn readers_share_and_keep_writers_out() {
    let lock = RwLock::new(1);

    let first = lock.read().unwrap();
    let second = lock.try_read().unwrap();
    assert_eq!(*first + *second, 2);
    assert!(matches!(lock.try_write(), Err(TryLockError::WouldBlock)));

    drop(first);
    assert!(matches!(lock.try_write(), Err(TryLockError::WouldBlock)));
    drop(second);
    *lock.try_write().unwrap() = 2;
    assert_eq!(*lock.read().unwrap(), 2);
}

#[test]
fn a_writer_keeps_everybody_out() {
    let lock = RwLock::new(1);

    let mut writer = lock.write().unwrap();
    *writer = 2;
    assert!(matches!(lock.try_read(), Err(TryLockError::WouldBlock)));
    assert!(matches!(lock.try_write(), Err(TryLockError::WouldBlock)));

    drop(writer);
    assert_eq!(*lock.try_read().unwrap(), 2);
}

/// The replacement says that it is never poisoned, which is the one intended difference.
#[test]
fn a_panic_unlocks_and_only_poisons_with_std() {
    let lock = RwLock::new(1);
    assert!(!lock.is_poisoned());

    assert!(panics(|| {
        let mut writer = lock.write().unwrap();
        *writer = 2;
        panic!("while locked");
    }));

    assert_eq!(lock.is_poisoned(), cfg!(feature = "std"));
    lock.clear_poison();
    assert!(!lock.is_poisoned());
    assert_eq!(*lock.try_write().unwrap(), 2);
}

#[test]
fn gives_access_without_locking_to_its_owner() {
    let mut lock = RwLock::from(1);
    *lock.get_mut().unwrap() += 1;
    assert_eq!(lock.into_inner().unwrap(), 2);

    assert_eq!(RwLock::<Option<u8>>::default().into_inner().unwrap(), None);
}

#[test]
fn debug_text_is_that_of_std() {
    let lock = RwLock::new("a");
    let expected = StdRwLock::new("a");
    assert_eq!(format!("{lock:?}"), format!("{expected:?}"));

    // Whether this is in quotes depends on the version of the standard library.
    let _writer = lock.write().unwrap();
    assert!(format!("{lock:?}").contains("<locked>"));
}
