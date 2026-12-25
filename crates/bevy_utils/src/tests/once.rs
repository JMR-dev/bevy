//! Tests of what happens only once: flags, and a function called on drop.

#[expect(deprecated, reason = "it has to work until it is removed")]
use crate::OnDrop;
use crate::{default, once, OnceFlag};
use core::{cell::Cell, mem};

#[test]
fn a_flag_is_new_only_once() {
    for flag in [OnceFlag::new(), OnceFlag::default()] {
        assert!(flag.set());
        assert!(!flag.set());
        assert!(!flag.set());
    }
}

#[test]
fn an_expression_runs_once_at_each_place() {
    let mut first = 0;
    let mut second = 0;
    for _ in 0..3 {
        once!(first += 1);
        once!(second += 1);
    }
    assert_eq!((first, second), (1, 1));
}

#[test]
#[expect(deprecated, reason = "it has to work until it is removed")]
fn a_function_runs_when_its_guard_is_dropped() {
    let calls = Cell::new(0);
    let guard = OnDrop::new(|| calls.set(calls.get() + 1));
    assert_eq!(calls.get(), 0);
    drop(guard);
    assert_eq!(calls.get(), 1);
    mem::forget(OnDrop::new(|| calls.set(calls.get() + 1)));
    assert_eq!(calls.get(), 1);
}

#[test]
fn default_infers_the_type() {
    #[derive(PartialEq, Debug)]
    struct Seven(u32);
    impl Default for Seven {
        fn default() -> Self {
            Self(7)
        }
    }
    let value: Seven = default();
    assert_eq!(value, Seven(7));
}
