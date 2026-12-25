//! Buffers show their capacity only in the error of a channel without a receiver, so the tests of
//! the pool read it there.

use crate::BufferedChannel;
use alloc::{vec, vec::Vec};
use async_channel::RecvError;
use bevy_platform::future::block_on;
use core::{
    future::Future,
    pin::pin,
    task::{Context, Waker},
};
use std::thread;

fn channel(chunk_size: usize) -> BufferedChannel<u32> {
    let mut channel = BufferedChannel::default();
    channel.chunk_size = chunk_size;
    channel
}

fn is_pending(future: impl Future) -> bool {
    pin!(future)
        .poll(&mut Context::from_waker(Waker::noop()))
        .is_pending()
}

/// The capacities of as many buffers as requested, all in use at the same time.
fn capacities(channel: &BufferedChannel<u32>, buffers: usize) -> Vec<usize> {
    let refused: Vec<_> = (0..buffers)
        .map(|_| {
            let (_, mut sender) = channel.unbounded();
            (0..)
                .find_map(|message| sender.send_blocking(message).err())
                .unwrap()
                .into_inner()
        })
        .collect();
    refused.iter().map(Vec::capacity).collect()
}

/// Puts buffers into the pool that hold the channel's current chunk size.
fn fill_pool(channel: &BufferedChannel<u32>, buffers: usize) {
    let (receiver, mut sender) = channel.unbounded();
    for message in 0..buffers * channel.chunk_size {
        sender.send_blocking(message as u32).unwrap();
    }
    let received: Vec<_> = (0..buffers)
        .map(|_| receiver.recv_blocking().unwrap())
        .collect();
    drop(received);
}

#[test]
fn sends_full_chunks_and_the_rest_on_drop() {
    let channel = channel(3);
    let (receiver, mut sender) = channel.unbounded();
    for message in 1..=7 {
        sender.send_blocking(message).unwrap();
    }
    assert_eq!(*receiver.recv_blocking().unwrap(), [1, 2, 3]);
    assert_eq!(*receiver.recv_blocking().unwrap(), [4, 5, 6]);
    assert!(is_pending(receiver.recv()));
    drop(sender);
    assert_eq!(*receiver.recv_blocking().unwrap(), [7]);
    assert_eq!(receiver.recv_blocking().err(), Some(RecvError));
}

#[test]
fn asynchronous_calls_send_the_same_chunks() {
    let channel = channel(2);
    let (receiver, mut sender) = channel.bounded(2);
    block_on(async {
        for message in 1..=3 {
            sender.send(message).await.unwrap();
        }
        assert_eq!(*receiver.recv().await.unwrap(), [1, 2]);
        assert!(is_pending(receiver.recv()));
        sender.flush();
        assert_eq!(*receiver.recv().await.unwrap(), [3]);
        drop(sender);
        assert_eq!(receiver.recv().await.err(), Some(RecvError));
    });
}

#[test]
fn a_bounded_channel_waits_when_it_is_full() {
    let channel = channel(1);
    let (receiver, mut sender) = channel.bounded(2);
    block_on(sender.send(1)).unwrap();
    block_on(sender.send(2)).unwrap();
    assert!(is_pending(sender.send(3)));
    assert_eq!(*receiver.recv_blocking().unwrap(), [1]);
    assert!(!is_pending(sender.send(4)));
}

#[test]
#[should_panic(expected = "capacity cannot be zero")]
fn a_bounded_channel_needs_space() {
    channel(1).bounded(0);
}

#[test]
fn messages_come_back_when_nobody_receives_them() {
    let channel = channel(2);
    let (receiver, mut sender) = channel.unbounded();
    drop(receiver);
    sender.send_blocking(1).unwrap();
    assert_eq!(sender.send_blocking(2).unwrap_err().into_inner(), [1, 2]);
    block_on(sender.send(3)).unwrap();
    assert_eq!(block_on(sender.send(4)).unwrap_err().into_inner(), [3, 4]);
}

#[test]
fn a_cloned_sender_starts_with_its_own_buffer() {
    let channel = channel(4);
    let (receiver, mut first) = channel.unbounded();
    first.send_blocking(1).unwrap();
    let mut second = first.clone();
    second.send_blocking(2).unwrap();
    drop(second);
    assert_eq!(*receiver.recv_blocking().unwrap(), [2]);
    drop(first);
    assert_eq!(*receiver.recv_blocking().unwrap(), [1]);
}

#[test]
fn received_messages_can_be_read_changed_and_taken() {
    let channel = channel(3);
    let (receiver, mut sender) = channel.unbounded();
    for message in [5, 6, 7] {
        sender.send_blocking(message).unwrap();
    }
    let mut received = receiver.recv_blocking().unwrap();
    for message in &mut received {
        *message *= 10;
    }
    received.swap(0, 2);
    assert_eq!((&received).into_iter().collect::<Vec<_>>(), [&70, &60, &50]);
    assert_eq!(received.drain().collect::<Vec<_>>(), [70, 60, 50]);
    assert!(received.is_empty());
}

#[test]
fn buffers_are_reused() {
    let mut channel = channel(64);
    fill_pool(&channel, 1);
    channel.chunk_size = 2;
    let capacities = capacities(&channel, 2);
    assert!(capacities[0] >= 64, "{capacities:?}");
    assert!(capacities[1] < 64, "{capacities:?}");
}

#[test]
fn the_pool_keeps_eight_buffers_at_most() {
    let mut channel = channel(64);
    fill_pool(&channel, 10);
    channel.chunk_size = 2;
    let capacities = capacities(&channel, 10);
    let reused = capacities.iter().filter(|&&capacity| capacity >= 64);
    assert_eq!(reused.count(), 8);
}

#[test]
fn the_pool_drops_buffers_below_the_chunk_size() {
    let mut channel = channel(16);
    fill_pool(&channel, 1);
    channel.chunk_size = 64;
    let (receiver, mut sender) = channel.unbounded();
    sender.send_blocking(1).unwrap();
    drop(sender);
    drop(receiver.recv_blocking());
    drop(receiver);

    channel.chunk_size = 2;
    let capacities = capacities(&channel, 1);
    assert!(capacities[0] < 16, "{capacities:?}");
}

#[test]
fn many_threads_send_and_receive_every_message_once() {
    const SENDERS: u32 = 4;
    const MESSAGES: u32 = 500;
    let channel = channel(7);
    let (receiver, sender) = channel.bounded(3);
    let mut received = thread::scope(|scope| {
        for first in 0..SENDERS {
            let mut sender = sender.clone();
            scope.spawn(move || {
                for message in 0..MESSAGES {
                    sender.send_blocking(first * MESSAGES + message).unwrap();
                }
            });
        }
        drop(sender);
        let receivers = [receiver.clone(), receiver].map(|receiver| {
            scope.spawn(move || {
                let mut messages = vec![];
                while let Ok(mut chunk) = receiver.recv_blocking() {
                    messages.extend(chunk.drain());
                }
                messages
            })
        });
        receivers
            .into_iter()
            .flat_map(|receiver| receiver.join().unwrap())
            .collect::<Vec<_>>()
    });
    received.sort_unstable();
    assert!(received.into_iter().eq(0..SENDERS * MESSAGES));
}
