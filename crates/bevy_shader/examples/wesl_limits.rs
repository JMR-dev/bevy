//! Compiles WESL just inside and just past each limit in `src/wesl_limits.rs`.
//!
//! The limits exist to keep the stack from overflowing. On the web, the browser provides that stack,
//! so only a browser can show that the limits fit it. `.github/start-wasm-example/images` runs this
//! there, both in a debug and in a release build.

use bevy_asset::{uuid::Uuid, AssetId};
use bevy_shader::{Shader, ShaderCache, ShaderCacheError, ShaderCacheSource};

/// What the limits are divided by. This must match `src/wesl_limits.rs`.
const DIVISOR: usize = match (cfg!(target_family = "wasm"), cfg!(debug_assertions)) {
    (false, _) => 1,
    (true, false) => 2,
    (true, true) => 8,
};

struct Limit {
    /// A shader that goes on for this long.
    shader: fn(usize) -> String,
    /// The longest shader that is accepted.
    longest: usize,
    /// What the message about a longer one says.
    refusal: String,
}

fn limits() -> [Limit; 6] {
    let operators = 1024 / DIVISOR;
    let blocks = 127 / DIVISOR;
    let declarations = 16_384 / DIVISOR;
    let beyond_ascii = 4096 / DIVISOR;
    [
        Limit {
            shader: |links| fragment(&format!("_ = x{};", "+x".repeat(links))),
            // The `=` counts, too
            longest: operators - 1,
            refusal: format!("chains over {operators} operators"),
        },
        Limit {
            shader: |flags| {
                let condition = "||A".repeat(flags);
                format!("@if(A{condition}) const c = 1; {}", fragment(""))
            },
            // Each `||` counts twice, and the brackets and the `=` count as well
            longest: operators / 2 - 1,
            refusal: format!("chains over {operators} operators"),
        },
        Limit {
            shader: |levels| nested("if x > 0.0 {", levels),
            // The function is a block, too
            longest: blocks - 1,
            refusal: format!("over {blocks} blocks nested"),
        },
        Limit {
            shader: |levels| nested("loop {", levels),
            longest: 12,
            refusal: "over 12 loops nested".to_string(),
        },
        Limit {
            shader: |aliases| {
                let chain: String = (0..aliases)
                    .rev()
                    .map(|index| format!("alias a{}=a{index};", index + 1))
                    .collect();
                format!("{chain} alias a0=f32; {}", fragment(""))
            },
            // `a0` and the function are two more
            longest: declarations - 2,
            refusal: format!("over {declarations} declarations"),
        },
        Limit {
            shader: |length| format!("const {} = 1; {}", "é".repeat(length), fragment("")),
            longest: beyond_ascii,
            refusal: format!("over {beyond_ascii} characters beyond ASCII"),
        },
    ]
}

fn fragment(body: &str) -> String {
    format!("@fragment fn main() -> @location(0) f32 {{ var x = 1.0; {body} return x; }}")
}

fn nested(open: &str, levels: usize) -> String {
    fragment(&format!("{}{}", open.repeat(levels), "}".repeat(levels)))
}

fn compile(source: String) -> Result<(), ShaderCacheError> {
    let mut cache = ShaderCache::new((), |(), source, _| match source {
        ShaderCacheSource::Wgsl(_) => Ok(()),
        ShaderCacheSource::SpirV(_) => unreachable!("WESL compiles to WGSL"),
    });
    let id = AssetId::Uuid { uuid: Uuid::nil() };
    cache.set_shader(id, Shader::from_wesl(source, "shaders/limit.wesl"));
    cache.get(0, id, &[]).map(|_| ())
}

fn check(limit: &Limit) -> Result<(), String> {
    let Limit {
        shader,
        longest,
        refusal,
    } = limit;
    log(&format!(
        "{longest} are accepted, and more are \"{refusal}\""
    ));
    compile(shader(*longest)).map_err(|error| format!("{longest} should compile: {error}"))?;
    match compile(shader(longest + 1)) {
        Err(ShaderCacheError::ProcessShaderError(message)) if message.contains(refusal) => Ok(()),
        other => Err(format!("one more should be {refusal:?}, but got {other:?}")),
    }
}

fn main() {
    for limit in &limits() {
        if let Err(problem) = check(limit) {
            log(&format!("ERROR {problem}"));
            return;
        }
    }
    log("Test successful");
}

#[cfg(not(target_family = "wasm"))]
#[expect(clippy::print_stdout, reason = "This is what the example is for")]
fn log(message: &str) {
    println!("{message}");
}

#[cfg(target_family = "wasm")]
fn log(message: &str) {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console, js_name = log)]
        fn console_log(message: &str);
    }

    console_log(message);
}
