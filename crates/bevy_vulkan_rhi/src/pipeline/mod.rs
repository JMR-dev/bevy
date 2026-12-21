//! Shader modules, pipelines and the pipeline cache.

#[expect(
    unsafe_code,
    reason = "creates, reads, merges and destroys pipeline caches"
)]
mod cache;
#[cfg(test)]
mod cache_tests;
#[expect(unsafe_code, reason = "creates compute pipelines")]
mod compute;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets and records dispatches")]
mod compute_tests;
pub mod envelope;
#[cfg(test)]
mod envelope_tests;
#[expect(unsafe_code, reason = "destroys pipelines")]
mod object;
#[expect(unsafe_code, reason = "creates and destroys shader modules")]
mod shader;
mod stage;
#[cfg(test)]
mod stage_tests;

pub use self::cache::{LoadOutcome, PipelineCache, PipelineCacheError};
pub use self::compute::ComputePipelineDesc;
pub use self::envelope::{CacheIdentity, EnvelopeError};
pub use self::object::Pipeline;
pub use self::shader::ShaderModule;
pub use self::stage::{
    check_spirv, spirv_words, split_flags, ShaderCode, ShaderStage, Specialization,
};

/// Why a shader module or pipeline couldn't be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PipelineError {
    /// The code isn't SPIR-V.
    #[error("invalid SPIR-V: {0}")]
    InvalidSpirv(&'static str),
    /// The request needs a device extension that isn't enabled.
    #[error("this needs {0} enabled")]
    NeedsExtension(&'static str),
    /// The request needs a feature that isn't enabled.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// The pipeline wasn't in the cache, and the request said not to
    /// compile it.
    #[error("the pipeline needs compiling, which the request ruled out")]
    CompileRequired,
    /// The description breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
}
