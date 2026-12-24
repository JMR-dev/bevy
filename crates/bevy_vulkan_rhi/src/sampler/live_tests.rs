//! Unit tests for counting a device's samplers.

use core::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use super::limits::SamplerCounts;
use super::live::LiveSamplers;
use super::SamplerError;

const MOST: SamplerCounts = SamplerCounts {
    samplers: 3,
    custom_border: 1,
};

#[test]
fn counts_go_up_to_the_limits_and_back_down() {
    let live = LiveSamplers::default();
    assert_eq!(live.add(MOST, true), Ok(()));
    let full = Err(SamplerError::LimitReached(1));
    assert_eq!(live.add(MOST, true), full, "one custom border color");
    assert_eq!(live.add(MOST, false), Ok(()));
    assert_eq!(live.add(MOST, false), Ok(()));
    let full = Err(SamplerError::LimitReached(3));
    assert_eq!(live.add(MOST, false), full);
    live.remove(true);
    assert_eq!(live.add(MOST, true), Ok(()));
    assert_eq!(live.add(MOST, false), full);
}

#[test]
fn threads_never_pass_the_limit_together() {
    let live = LiveSamplers::default();
    let held = AtomicU32::new(0);
    let add_and_remove = || {
        for _ in 0..10_000 {
            if live.add(MOST, false).is_ok() {
                let others = held.fetch_add(1, Ordering::Relaxed);
                assert!(others < MOST.samplers, "{others} others");
                held.fetch_sub(1, Ordering::Relaxed);
                live.remove(false);
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(add_and_remove);
        }
    });
    for _ in 0..MOST.samplers {
        assert_eq!(live.add(MOST, false), Ok(()), "every place is free again");
    }
}
