//! Tests of what the utilities promise in their documentation.

mod atomic_id;
mod bloom_filter;
#[cfg(feature = "buffered_channel")]
mod buffered_channel;
crate::cfg::alloc! {
    mod debug_name;
    mod maps;
    mod memory_size;
}
mod once;
#[cfg(feature = "parallel")]
mod parallel;
