//! Benchmarks for the part of GPU batching that runs on the CPU, without a GPU.
//!
//! - [`systems`] runs only the batching systems, on phases that the real renderer has filled.
//! - [`bins`] measures how entities enter and leave the bins of a phase.
//! - [`frame`] measures whole frames of the render world.
//!
//! All measured work happens on one thread, so these don't show how well systems run in parallel.

use criterion::criterion_main;

mod bins;
mod checks;
mod frame;
mod headless;
mod scene;
mod systems;

criterion_main!(systems::benches, bins::benches, frame::benches);
