use crate::{panics, THREADS};
use bevy_platform::sync::{Mutex, TryLockError};
use std::{sync::Mutex as StdMutex, thread};

#[test]
fn lets_in_one_thread_at_a_time() {
    const ROUNDS: usize = 50;
    static COUNTER: Mutex<usize> = Mutex::new(0);

    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    let mut counter = COUNTER.lock().unwrap();
                    let before = *counter;
                    // Another thread that got in now would count from the same number.
                    thread::yield_now();
                    *counter = before + 1;
                }
            });
        }
    });

    assert_eq!(*COUNTER.lock().unwrap(), THREADS * ROUNDS);
}

#[test]
fn try_lock_refuses_until_the_guard_is_gone() {
    let mutex = Mutex::new(1);

    let mut guard = mutex.lock().unwrap();
    assert!(matches!(mutex.try_lock(), Err(TryLockError::WouldBlock)));
    *guard = 2;
    drop(guard);

    let guard = mutex.try_lock().unwrap();
    assert_eq!(*guard, 2);
    assert!(matches!(mutex.try_lock(), Err(TryLockError::WouldBlock)));
}

/// The replacement says that it is never poisoned, which is the one intended difference.
#[test]
fn a_panic_unlocks_and_only_poisons_with_std() {
    let mutex = Mutex::new(1);
    assert!(!mutex.is_poisoned());

    assert!(panics(|| {
        let mut guard = mutex.lock().unwrap();
        *guard = 2;
        panic!("while locked");
    }));

    assert_eq!(mutex.is_poisoned(), cfg!(feature = "std"));
    mutex.clear_poison();
    assert!(!mutex.is_poisoned());
    assert_eq!(*mutex.try_lock().unwrap(), 2);
}

#[test]
fn gives_access_without_locking_to_its_owner() {
    let mut mutex = Mutex::from(1);
    *mutex.get_mut().unwrap() += 1;
    assert_eq!(mutex.into_inner().unwrap(), 2);

    assert_eq!(Mutex::<Option<u8>>::default().into_inner().unwrap(), None);
}

#[test]
fn holds_values_without_a_known_size() {
    let mutex: &Mutex<[u8]> = &Mutex::new([1, 2, 3]);
    mutex.lock().unwrap()[1] = 4;
    assert_eq!(*mutex.lock().unwrap(), [1, 4, 3]);
}

#[test]
fn debug_text_is_that_of_std() {
    let mutex = Mutex::new("a");
    let expected = StdMutex::new("a");
    assert_eq!(format!("{mutex:?}"), format!("{expected:?}"));

    // Whether this is in quotes depends on the version of the standard library.
    let _guard = mutex.lock().unwrap();
    assert!(format!("{mutex:?}").contains("<locked>"));
}
