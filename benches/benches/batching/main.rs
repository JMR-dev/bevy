//! Benchmarks for the part of GPU batching that runs on the CPU, without a GPU.
//!
//! - [`systems`] runs only the batching systems, on phases that the real renderer has filled.
//! - [`bins`] measures how entities enter and leave the bins of a phase.
//! - [`frame`] measures whole frames of the render world.
//!
//! All measured work happens on one thread, so these don't show how well systems run in parallel.
//!
//! To compare two versions, keep the benchmark on one core, for example with `taskset -c 8` on
//! Linux. Many CPUs have fast and slow cores, and moving between them looks like a regression. If
//! other programs are running, measure the two in turn several times and compare the pairs: a busy
//! computer slows down both by up to 20%.

use core::time::Duration;
use criterion::{criterion_main, Criterion};

mod bins;
mod checks;
mod frame;
mod headless;
mod scene;
mod systems;

criterion_main!(systems::benches, bins::benches, frame::benches);

/// Measures for a shorter time than by default, which is enough for work on one thread.
fn config() -> Criterion {
    Criterion::default()
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3))
}
