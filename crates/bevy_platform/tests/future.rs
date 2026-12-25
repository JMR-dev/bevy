//! Tests for [`block_on`], which has three implementations: one of its own, and those of the features
//! `async-io` and `futures-lite`.

// Miri lacks a system call that `async-io` needs.
#![cfg(not(all(miri, feature = "async-io")))]

use bevy_platform::future::block_on;
use core::{
    future::{poll_fn, ready},
    task::Poll,
};

#[test]
fn returns_what_the_future_does() {
    assert_eq!(block_on(ready("done")), "done");
    // The future can borrow, and hold a value over an `await`.
    let text = String::from("ab");
    let part = block_on(async {
        let part = &text[1..];
        ready(()).await;
        part
    });
    assert_eq!(part, "b");
}

#[test]
fn polls_until_the_future_is_ready() {
    let mut polls = 0;
    let result = block_on(poll_fn(|context| {
        polls += 1;
        if polls < 4 {
            context.waker().wake_by_ref();
            Poll::Pending
        } else {
            Poll::Ready("done")
        }
    }));
    assert_eq!((result, polls), ("done", 4));
}

/// The crate's own implementation promises to be busy until the future is ready. The others would
/// wait forever here.
#[cfg(not(any(feature = "async-io", feature = "futures-lite")))]
#[test]
fn needs_no_wake_up() {
    let mut polls = 0;
    block_on(poll_fn(|_| {
        polls += 1;
        if polls < 4 {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    }));
    assert_eq!(polls, 4);
}
