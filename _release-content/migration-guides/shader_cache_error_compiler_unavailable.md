---
title: "`ShaderCacheError` has a new variant, `CompilerUnavailable`"
pull_requests: []
---

Shaders are compiled on a thread with a large stack. If the system can't start
one, `ShaderCache::get` now returns `ShaderCacheError::CompilerUnavailable`.
Nothing is wrong with the shader then, so ask for it again later, as for
`ShaderNotLoaded` and `ShaderImportNotYetAvailable`. `PipelineCache` does so on
its own, but the state of a pipeline is `CachedPipelineState::Err` in between. If
you look at that state, keep waiting on this error.

After too many failures in a row for the same pipeline, `ShaderCache::get`
returns `ProcessShaderError` instead, so you don't need a limit of your own.

```rust
match error {
    ShaderCacheError::ShaderNotLoaded(_)
    | ShaderCacheError::ShaderImportNotYetAvailable
    // Add this:
    | ShaderCacheError::CompilerUnavailable(_) => try_again_later(),
    ShaderCacheError::ProcessShaderError(_)
    | ShaderCacheError::CreateShaderModule(_) => give_up(),
}
```
