//! Shader modules, pipelines and the pipeline cache.

#[expect(
    unsafe_code,
    reason = "creates, reads, merges and destroys pipeline caches"
)]
mod cache;
#[cfg(test)]
mod cache_tests;
pub mod envelope;
#[cfg(test)]
mod envelope_tests;

pub use self::cache::{LoadOutcome, PipelineCache, PipelineCacheError};
pub use self::envelope::{CacheIdentity, EnvelopeError};
