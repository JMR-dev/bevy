# WESL compilation

**Files:** `crates/bevy_shader/src/shader.rs`, `shader_cache.rs` and `lib.rs`, `crates/bevy_shader/Cargo.toml`,
`crates/bevy_render/src/render_resource/pipeline_cache.rs`, `examples/shader/compute_shader_game_of_life.rs`.

New files that belong to this: `hex_floats.rs`, `nesting.rs`, `wesl_*.rs` and `shader_cache/`, all in `crates/bevy_shader/src/`,
and `_release-content/migration-guides/shader_cache_error_compiler_unavailable.md`.

## What differs

- WESL is parsed and compiled on a thread with a large stack, and only within limits on nesting and size.
  Upstream does both on the caller's stack, without limits.
- `ShaderCache::get` wraps upstream's function, which is called `get_or_compile` here.
- It calls `wesl_driver::compile` instead of `wesl::compile`.
- `ShaderCacheError` and `ShaderLoaderError` have a new variant, `CompilerUnavailable`, for when no thread can start.
  `PipelineCache` and the example try again after it.
- Hexadecimal floats are rewritten as decimal ones before parsing.
- The module `nesting` is public. `bevy_vulkan` uses it too.
- `wesl` and `wgsl-types` are pinned to exactly one version, since `Cargo.lock` isn't in git.

Some of upstream's code moved:

- The `wesl::CompileOptions` in `shader_cache.rs` are gone. `wesl_driver.rs` always does what they asked for.
- Finding the modules that a compiled shader uses is in `compile_wesl`.
- Finding a shader's imports is in `Shader::read_imports`, no longer in `Shader::from_wesl`.

## Why

A small or generated shader could overflow the stack and end the app, hang the compiler, lose a declaration, or get a wrong number.
Most of this works around bugs in `wesl` 0.6 and `lexical`.

## In a merge

- Keep upstream's changes to what `get_or_compile` does, such as shader defs and imports.
  Keep our call to `on_own_stack` and `compile_wesl`, and our mapping of errors.
- Apply upstream's changes to code that moved by hand in its new place.
- If upstream matches on `ShaderCacheError` in a new place, treat `CompilerUnavailable` like `ShaderNotLoaded`.
- If upstream updates `wesl`, `Cargo.toml` conflicts. Take the new version for `wgsl-types` too, with the same features, and keep the `=`.
  Then check `wesl_driver.rs`, which calls the single passes of `wesl`, against the new version.
- Run `cargo test -p bevy_shader -p bevy_vulkan`.

## Goes away when

`wesl` fixes these bugs. Then remove the workarounds one at a time, as their tests keep passing without them.
`nesting` and `CompilerUnavailable` have to stay for as long as `bevy_vulkan` uses them.
