//! One of each kind of code that the checker has to tell apart.

pub mod area;
pub mod conditional;
pub mod generated;
pub mod limits;
pub mod platform;
#[cfg(target_arch = "wasm32")]
pub mod web;

#[cfg(test)]
mod checks;
