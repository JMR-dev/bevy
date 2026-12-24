//! Limits how often a shader is compiled again when no thread can start for it.

use bevy_platform::collections::HashMap;
use tracing::warn;

use super::{CachedPipelineId, ShaderCacheError};

/// How often in a row a pipeline may ask for a shader while no thread can start
/// to compile it. The renderer takes some seconds for this many.
pub(super) const MAX_FAILED_STARTS: u32 = 120;

/// How often in a row no thread could start for each pipeline.
#[derive(Default)]
pub(super) struct FailedStarts(HashMap<CachedPipelineId, u32>);

impl FailedStarts {
    /// Counts an error of a pipeline, and returns what to tell the caller, who
    /// tries again after [`ShaderCacheError::CompilerUnavailable`].
    pub(super) fn limit(
        &mut self,
        pipeline: CachedPipelineId,
        error: ShaderCacheError,
    ) -> ShaderCacheError {
        if !matches!(error, ShaderCacheError::CompilerUnavailable(_)) {
            self.reset(pipeline);
            return error;
        }
        let failures = self.0.entry(pipeline).or_default();
        *failures += 1;
        if *failures == 1 {
            warn!("{error}. Trying again.");
        }
        if *failures < MAX_FAILED_STARTS {
            return error;
        }
        self.reset(pipeline);
        ShaderCacheError::ProcessShaderError(format!("{error}, {MAX_FAILED_STARTS} times in a row"))
    }

    /// Forgets the failures of a pipeline, once it has its shader.
    pub(super) fn reset(&mut self, pipeline: CachedPipelineId) {
        self.0.remove(&pipeline);
    }
}
