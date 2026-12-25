use bevy_platform::sync::{LockResult, PoisonError, TryLockError, TryLockResult};
use std::{
    error::Error,
    sync::{PoisonError as StdPoisonError, TryLockError as StdTryLockError},
};

#[test]
fn poison_error_gives_back_the_guard() {
    let mut error = PoisonError::new(1);
    assert_eq!(*error.get_ref(), 1);
    *error.get_mut() = 2;
    assert_eq!(error.into_inner(), 2);
}

#[test]
fn a_poison_error_becomes_a_try_lock_error() {
    fn unlock(result: LockResult<u8>) -> TryLockResult<u8> {
        Ok(result?)
    }
    assert!(matches!(unlock(Ok(1)), Ok(1)));
    let Err(TryLockError::Poisoned(error)) = unlock(Err(PoisonError::new(2))) else {
        panic!("not poisoned");
    };
    assert_eq!(error.into_inner(), 2);
}

#[test]
fn texts_are_those_of_std() {
    fn texts(error: &dyn Error) -> [String; 2] {
        [format!("{error}"), format!("{error:?}")]
    }

    let poisoned = PoisonError::new(1);
    let expected = StdPoisonError::new(1);
    assert_eq!(texts(&poisoned), texts(&expected));

    let poisoned = TryLockError::from(poisoned);
    let expected = StdTryLockError::from(expected);
    assert_eq!(texts(&poisoned), texts(&expected));

    let blocked = TryLockError::<u8>::WouldBlock;
    let expected = StdTryLockError::<u8>::WouldBlock;
    assert_eq!(texts(&blocked), texts(&expected));
}
