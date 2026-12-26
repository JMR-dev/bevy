//! What the tests of incremental layout are made of: a tree as plain data, random edits to
//! it, worlds that follow them, and the comparison of their layouts.

pub mod case;
mod known;
pub mod random;
mod rng;
pub mod run;
pub mod shrink;
pub mod style;
pub mod tree;
pub mod world;
