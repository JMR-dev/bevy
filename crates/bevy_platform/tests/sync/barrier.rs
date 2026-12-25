use crate::THREADS;
use bevy_platform::sync::Barrier;
use core::time::Duration;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Barrier as StdBarrier,
    },
    thread,
};

/// Far more than a thread needs. Only a wrong barrier takes this long, since it never opens.
const TIME_LIMIT: Duration = Duration::from_secs(30);

#[test]
fn holds_threads_until_all_are_there_and_names_one_leader() {
    const ROUNDS: usize = 3;
    static BARRIER: Barrier = Barrier::new(THREADS);
    static ARRIVED: AtomicUsize = AtomicUsize::new(0);

    let (sender, receiver) = mpsc::channel();
    let start = |_| {
        let sender = sender.clone();
        // Not in a scope, which would wait forever for threads that are stuck.
        thread::spawn(move || {
            for round in 1..=ROUNDS {
                ARRIVED.fetch_add(1, Ordering::Relaxed);
                let is_leader = BARRIER.wait().is_leader();
                let all_were_there = ARRIVED.load(Ordering::Relaxed) >= round * THREADS;
                sender.send((is_leader, all_were_there)).unwrap();
            }
        })
    };
    let threads: Vec<_> = (0..THREADS).map(start).collect();

    let mut leaders = 0;
    for _ in 0..ROUNDS * THREADS {
        let (is_leader, all_were_there) = receiver
            .recv_timeout(TIME_LIMIT)
            .expect("the barrier should open");
        assert!(all_were_there);
        leaders += usize::from(is_leader);
    }
    assert_eq!(leaders, ROUNDS);
    for thread in threads {
        thread.join().unwrap();
    }
}

#[test]
fn debug_text_is_that_of_std() {
    let barrier = Barrier::new(1);
    let expected = StdBarrier::new(1);
    assert_eq!(format!("{barrier:?}"), format!("{expected:?}"));
    // Who waits alone is the leader.
    assert_eq!(
        format!("{:?}", barrier.wait()),
        format!("{:?}", expected.wait())
    );
}
