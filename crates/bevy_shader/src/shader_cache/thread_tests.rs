//! Tests of the thread that shaders are compiled on: what happens when it can't
//! start, and that its stack is large enough.

use bevy_asset::uuid::Uuid;

use super::failed_starts::MAX_FAILED_STARTS;
use super::*;
use crate::wesl_limits::MAX_DECLARATIONS;
use crate::wesl_limits_tests::TOO_MUCH_STACK;

const ID: AssetId<Shader> = AssetId::Uuid {
    uuid: Uuid::from_u128(1),
};

const MAIN: &str = "@fragment fn main() -> @location(0) f32 { return c0; }";

/// A cache with one WESL shader, which compiles.
fn cache_with(source: String) -> ShaderCache<String, ()> {
    let mut cache = ShaderCache::new((), |(), source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => panic!("expected WGSL"),
    });
    cache.set_shader(ID, Shader::from_wesl(source, "main.wesl"));
    cache
}

/// Asks for the shader as often as `pipeline` may while no thread can start.
#[track_caller]
fn assert_retried<T: core::fmt::Debug>(
    cache: &mut ShaderCache<T, ()>,
    pipeline: CachedPipelineId,
    times: u32,
) {
    for _ in 0..times {
        let error = cache.get(pipeline, ID, &[]).unwrap_err();
        assert!(
            matches!(error, ShaderCacheError::CompilerUnavailable(_)),
            "{error}"
        );
    }
}

#[track_caller]
fn assert_given_up<T: core::fmt::Debug>(cache: &mut ShaderCache<T, ()>) {
    let error = cache.get(0, ID, &[]).unwrap_err();
    assert!(
        matches!(error, ShaderCacheError::ProcessShaderError(_)),
        "{error}"
    );
}

#[test]
fn shaders_are_retried_while_no_thread_can_start() {
    let source = format!("const c0 = 1.0; {MAIN}");
    let mut cache = cache_with(source.clone());
    cache.stack_bytes = TOO_MUCH_STACK;
    assert_retried(&mut cache, 0, MAX_FAILED_STARTS - 1);
    // Each pipeline has its own count.
    assert_retried(&mut cache, 1, 1);

    // Success starts the count anew.
    cache.stack_bytes = STACK_BYTES;
    cache.get(0, ID, &[]).unwrap();
    cache.set_shader(ID, Shader::from_wesl(source, "main.wesl"));

    // So does giving up, since the renderer asks again once the shader changes.
    cache.stack_bytes = TOO_MUCH_STACK;
    for _ in 0..2 {
        assert_retried(&mut cache, 0, MAX_FAILED_STARTS - 1);
        assert_given_up(&mut cache);
    }
}

/// Another pipeline may compile a shader first, or the shader may have a
/// mistake. Either way a thread started, which ends the row of failures.
#[test]
fn any_other_result_starts_the_count_anew() {
    let source = format!("const c0 = 1.0; {MAIN}");
    let mut cache = cache_with(source.clone());
    for ends_the_row in ["another pipeline", "a mistake"] {
        cache.stack_bytes = TOO_MUCH_STACK;
        assert_retried(&mut cache, 0, MAX_FAILED_STARTS - 1);
        cache.stack_bytes = STACK_BYTES;
        if ends_the_row == "a mistake" {
            cache.set_shader(ID, Shader::from_wesl("const c0 = ;", "main.wesl"));
            cache.get(0, ID, &[]).unwrap_err();
        } else {
            cache.get(1, ID, &[]).unwrap();
            cache.get(0, ID, &[]).unwrap();
        }
        cache.set_shader(ID, Shader::from_wesl(source.clone(), "main.wesl"));
        cache.stack_bytes = TOO_MUCH_STACK;
        assert_retried(&mut cache, 0, 1);
        cache.stack_bytes = STACK_BYTES;
        cache.get(0, ID, &[]).unwrap();
        cache.set_shader(ID, Shader::from_wesl(source.clone(), "main.wesl"));
    }
}

/// A pipeline asks for the shaders of its stages one after the other, so one
/// that is compiled mustn't hide that another never is.
#[test]
fn a_compiled_shader_does_not_keep_another_retrying() {
    let mut cache = cache_with(format!("const c0 = 1.0; {MAIN}"));
    cache.get(0, ID, &[]).unwrap();
    cache.stack_bytes = TOO_MUCH_STACK;
    let fragment = [ShaderDefVal::from("FRAGMENT")];
    for _ in 1..MAX_FAILED_STARTS {
        cache.get(0, ID, &[]).unwrap();
        let error = cache.get(0, ID, &fragment).unwrap_err();
        assert!(matches!(error, ShaderCacheError::CompilerUnavailable(_)));
    }
    cache.get(0, ID, &[]).unwrap();
    let error = cache.get(0, ID, &fragment).unwrap_err();
    assert!(matches!(error, ShaderCacheError::ProcessShaderError(_)));
}

#[test]
fn module_loading_is_retried_while_no_thread_can_start() {
    let mut cache = ShaderCache::<(), ()>::new((), |(), _, _| {
        Err(ShaderCacheError::CompilerUnavailable("busy".to_string()))
    });
    cache.set_shader(ID, Shader::from_wgsl("", "main.wgsl"));
    assert_retried(&mut cache, 0, MAX_FAILED_STARTS - 1);
    assert_given_up(&mut cache);
}

/// Each declaration is followed from the one before it, on the stack. A quarter
/// of the most that may be is quicker to compile than all of them, and should
/// need less than half of a quarter of the stack.
#[test]
fn the_longest_chain_of_declarations_fits_the_stack() {
    let count = MAX_DECLARATIONS / 4;
    let chain: String = (1..count)
        .map(|i| format!("const c{}=c{i};", i - 1))
        .collect();
    let mut cache = cache_with(format!("{chain} const c{}=1.0; {MAIN}", count - 1));
    cache.stack_bytes = STACK_BYTES / 4 / 2;
    cache.get(0, ID, &[]).unwrap();
}
