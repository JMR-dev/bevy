//! Runs the tasks of the asset system on the thread that measures them.
//!
//! With threads of their own, the time would depend on how fast the operating system wakes them,
//! which varies much more than the work itself.

use bevy_tasks::{futures_lite::future::yield_now, ComputeTaskPool, IoTaskPool, TaskPoolBuilder};
use core::future::Future;

/// Creates the global task pools without threads. Call this before anything else can create them.
pub fn init_task_pools() {
    ComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(0).build());
    let pool = IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(0).build());
    assert_eq!(pool.thread_num(), 0, "another benchmark created the pool");
}

/// Runs `future` to its end, and other I/O tasks while it waits.
pub fn run<T: Send + 'static>(future: impl Future<Output = T> + Send) -> T {
    IoTaskPool::get()
        .scope(|scope| scope.spawn(future))
        .pop()
        .expect("one task was spawned")
}

/// Lets each I/O task that can make progress do so.
///
/// Tasks take turns, so this one returns after the others have had several. A task that reads
/// from memory never waits, so it needs only one.
pub fn run_io_tasks() {
    const TURNS: usize = 4;
    run(async {
        for _ in 0..TURNS {
            yield_now().await;
        }
    });
}
