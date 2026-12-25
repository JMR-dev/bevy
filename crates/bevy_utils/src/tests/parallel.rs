use crate::Parallel;
use alloc::{vec, vec::Vec};
use std::{sync::Barrier, thread};

/// Two threads that exist at the same time, so that they can't share a value, each with three.
fn two_queues() -> Parallel<Vec<u32>> {
    let queues = Parallel::<Vec<u32>>::default();
    let both_done = Barrier::new(2);
    thread::scope(|scope| {
        for first in [10, 20] {
            let (queues, both_done) = (&queues, &both_done);
            scope.spawn(move || {
                queues.scope(|queue| queue.extend([first, first + 1]));
                queues.borrow_local_mut().push(first + 2);
                both_done.wait();
            });
        }
    });
    queues
}

#[test]
fn every_thread_has_its_own_value() {
    let mut queues = two_queues();
    let mut values: Vec<_> = queues.iter_mut().map(|queue| queue.clone()).collect();
    values.sort();
    assert_eq!(values, [[10, 11, 12], [20, 21, 22]]);

    queues.clear();
    assert_eq!(queues.iter_mut().count(), 0);
}

#[test]
fn a_value_is_made_once() {
    let mut values = Parallel::<u32>::default();
    assert_eq!(values.scope_or(|| 5, |value| *value * 2), 10);
    *values.borrow_local_mut_or(|| panic!("this thread has a value")) += 1;
    assert_eq!(
        values.scope(|value| core::mem::replace(value, 9)),
        6,
        "the default replaced the value"
    );
    assert_eq!(values.iter_mut().collect::<Vec<_>>(), [&9]);
}

#[test]
fn draining_empties_all_queues() {
    let mut queues = two_queues();
    let mut drained: Vec<_> = queues.drain().collect();
    drained.sort_unstable();
    assert_eq!(drained, [10, 11, 12, 20, 21, 22]);
    assert_eq!(queues.drain().count(), 0);
}

#[test]
fn draining_in_part_drops_only_the_queue_it_started() {
    let mut queues = two_queues();
    let first = queues.drain().next().unwrap();
    let mut rest: Vec<_> = queues.drain().collect();
    rest.sort_unstable();
    let other = if first == 10 { 20 } else { 10 };
    assert_eq!(rest, [other, other + 1, other + 2]);
}

#[test]
fn draining_into_a_vector_appends() {
    let mut queues = two_queues();
    let mut all = vec![1];
    queues.drain_into(&mut all);
    assert_eq!(all[0], 1);
    all.sort_unstable();
    assert_eq!(all, [1, 10, 11, 12, 20, 21, 22]);
    assert!(queues.iter_mut().all(|queue| queue.is_empty()));
}
