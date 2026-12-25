//! Benchmarks for loading assets, for their `.meta` files and for the asset processor.
//!
//! All files are in memory, and all work happens on one thread. So these measure the CPU time of
//! the asset system, not the disk, nor how well loading spreads over threads.

use criterion::criterion_main;

mod document;
mod loading;
mod meta;
mod processing;
mod single_thread;

criterion_main!(loading::benches, meta::benches, processing::benches);
