//! Benchmarks for loading assets, for their `.meta` files and for the asset processor.
//!
//! All files are in memory, and all work happens on one thread. So these measure the CPU time of
//! the asset system, not the disk, nor how well loading spreads over threads.
//!
//! To compare two versions, keep the benchmark on one core, for example with `taskset -c 8` on
//! Linux. Many CPUs have fast and slow cores, and moving between them looks like a regression. If
//! other programs are running, measure the two in turn several times and compare the pairs: a busy
//! computer slows down both by up to 20%.

use core::time::Duration;
use criterion::{criterion_main, Criterion};

mod document;
mod loading;
mod meta;
mod processing;
mod single_thread;

criterion_main!(loading::benches, meta::benches, processing::benches);

/// Measures for a shorter time than by default, which is enough for work on one thread.
fn config() -> Criterion {
    Criterion::default()
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3))
}
