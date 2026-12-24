//! Limits how often a shader is compiled again when no thread can start for it.

use bevy_asset::AssetId;
use bevy_platform::collections::HashMap;
use tracing::warn;

use super::{CachedPipelineId, Shader, ShaderCacheError, ShaderDefVal};

/// How often in a row a pipeline may ask for a shader while no thread can start
/// to compile it. The renderer takes some seconds for this many.
pub(super) const MAX_FAILED_STARTS: u32 = 120;

/// A shader that a pipeline asks for. One pipeline can ask for several.
type Request = (CachedPipelineId, AssetId<Shader>, Box<[ShaderDefVal]>);

/// How often in a row no thread could start for each request.
#[derive(Default)]
pub(super) struct FailedStarts(HashMap<Request, u32>);

impl FailedStarts {
    /// Counts the result of a request, and returns what to tell the caller, who
    /// tries again after [`ShaderCacheError::CompilerUnavailable`].
    pub(super) fn limit<T>(
        &mut self,
        (pipeline, id, shader_defs): (CachedPipelineId, AssetId<Shader>, &[ShaderDefVal]),
        result: Result<T, ShaderCacheError>,
    ) -> Result<T, ShaderCacheError> {
        let failed = matches!(result, Err(ShaderCacheError::CompilerUnavailable(_)));
        // There is nearly always nothing to look up.
        if !failed && self.0.is_empty() {
            return result;
        }
        let request = (pipeline, id, shader_defs.into());
        let error = match result {
            Err(error) if failed => error,
            other => {
                self.0.remove(&request);
                return other;
            }
        };
        let failures = self.0.entry(request.clone()).or_default();
        *failures += 1;
        if *failures == 1 {
            warn!("{error}. Trying again.");
        }
        if *failures < MAX_FAILED_STARTS {
            return Err(error);
        }
        self.0.remove(&request);
        Err(ShaderCacheError::ProcessShaderError(format!(
            "{error}, {MAX_FAILED_STARTS} times in a row"
        )))
    }
}
