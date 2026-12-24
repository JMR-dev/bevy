//! Limits on WESL, so that no small shader takes the compiler very long, and
//! none overflows the stack. An overflow ends the process, and can't be caught.
//!
//! The WESL compiler follows nesting by recursion, without a limit. So it runs
//! on a thread with [`STACK_BYTES`] of stack, and what this module accepts
//! needs less than half of that. This is the most stack wesl 0.6 was seen to
//! use for each level on 64-bit Linux, in bytes:
//!
//! | Nesting                           | Debug  | Optimized |
//! | --------------------------------- | ------ | --------- |
//! | Operator, in an `@if`             | 6,800  | 1,200     |
//! | Operator, elsewhere               | 2,700  | 640       |
//! | `<` that may open a template list | 10,500 | 4,200     |
//! | Block                             | 37,600 | 10,700    |
//! | Declaration that uses another one | 2,400  | 920       |
//! | Template list around such a use   | 6,400  | 440       |
//! | Character beyond ASCII in a token | 6,400  | 0         |

use alloc::borrow::Cow;
use core::cell::Cell;

use wesl::error::{Diagnostic, Error, ResolveError};
use wesl::syntax::ModulePath;
use wesl::Resolver;

use crate::nesting::{blank_comments, Nesting};

/// The stack WESL is compiled on. Only what is used takes up memory.
///
/// The limits here allow 11 MiB of operators, 5 MiB of blocks, 38 MiB of
/// declarations and 25 MiB for a token in a debug build.
pub(crate) const STACK_BYTES: usize = 128 << 20;

/// The most operators, brackets and members that can depend on each other in
/// one statement.
const MAX_OPERATORS: u32 = 1024;

/// The most blocks inside each other. WGSL lets compilers refuse more.
const MAX_BLOCKS: u32 = 127;

/// The most `loop` blocks inside each other. The compiler resolves `@if` twice
/// in each, so every level doubles the time.
const MAX_LOOPS: u32 = 12;

/// The most declarations in a shader and all modules it uses. A declaration
/// counts as [`TEMPLATE_COST`] more for each level of template lists in it.
pub(crate) const MAX_DECLARATIONS: u32 = 16_384;

/// How many declarations take as much stack as a template list around the use
/// of one.
const TEMPLATE_COST: u32 = 3;

/// The most characters beyond ASCII in one name or one stretch of blank space.
/// Without optimizations, the lexer recurses for each.
const MAX_BEYOND_ASCII: usize = 4096;

/// The most bytes of a shader and all modules it uses that the compiler may
/// read again to find template lists, by [`Nesting::reread`]. This many take up
/// to half a second in a debug build. All of Bevy's own shaders add up to 45 KiB.
const MAX_REREAD: u32 = 128 << 10;

/// What counts against the limits on a shader together with all modules it uses.
#[derive(Clone, Copy, Default)]
pub(crate) struct Total {
    declarations: u32,
    reread: u32,
}

/// Refuses source code that nests too deeply to compile. `others` is the total
/// of the other modules of the same shader. Returns the total with this one.
pub(crate) fn check_nesting(source: &str, others: Total) -> Result<Total, String> {
    let code = blank_comments(source);
    if most_beyond_ascii(&code) > MAX_BEYOND_ASCII {
        return Err(format!(
            "a name or blank space has over {MAX_BEYOND_ASCII} characters beyond ASCII"
        ));
    }
    let nesting = Nesting::of(&code);
    if nesting.operators > MAX_OPERATORS {
        return Err(format!("a statement chains over {MAX_OPERATORS} operators"));
    }
    if nesting.blocks > MAX_BLOCKS {
        return Err(format!("the shader has over {MAX_BLOCKS} blocks nested"));
    }
    if nesting.loops > MAX_LOOPS {
        return Err(format!("the shader has over {MAX_LOOPS} loops nested"));
    }
    let declarations = nesting
        .templates
        .saturating_mul(TEMPLATE_COST)
        .saturating_add(nesting.declarations)
        .saturating_add(others.declarations);
    if declarations > MAX_DECLARATIONS {
        return Err(format!(
            "the shader and its imports have over {MAX_DECLARATIONS} declarations, \
             counting {TEMPLATE_COST} more for each level of template lists"
        ));
    }
    let reread = nesting.reread.saturating_add(others.reread);
    if reread > MAX_REREAD {
        return Err(format!(
            "the shader and its imports have too many `<` inside each other: over \
             {MAX_REREAD} bytes would be read again to find template lists"
        ));
    }
    Ok(Total {
        declarations,
        reread,
    })
}

/// The most characters beyond ASCII without punctuation between them, which is
/// at least as many as any name or blank space has.
fn most_beyond_ascii(code: &str) -> usize {
    code.split(|c: char| c.is_ascii_punctuation() && c != '_')
        .map(|text| text.chars().filter(|c| !c.is_ascii()).count())
        .max()
        .unwrap_or(0)
}

/// A resolver that refuses modules by [`check_nesting`]. It adds up all it
/// resolves, so each shader compiled needs a new one.
pub(crate) struct LimitedResolver<R> {
    resolver: R,
    total: Cell<Total>,
}

impl<R> LimitedResolver<R> {
    pub(crate) fn new(resolver: R) -> Self {
        Self {
            resolver,
            total: Cell::default(),
        }
    }
}

impl<R: Resolver> Resolver for LimitedResolver<R> {
    fn resolve_source<'a>(&'a self, path: &ModulePath) -> Result<Cow<'a, str>, ResolveError> {
        let source = self.resolver.resolve_source(path)?;
        let total = check_nesting(&source, self.total.get()).map_err(|reason| {
            Diagnostic::from(Error::Custom(reason))
                .with_module_path(path.clone(), self.display_name(path))
        })?;
        self.total.set(total);
        Ok(source)
    }

    fn display_name(&self, path: &ModulePath) -> Option<String> {
        self.resolver.display_name(path)
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        self.resolver.canonical_path(path)
    }
}

/// Runs `compile` on a thread with `stack_bytes` of stack, which should be
/// [`STACK_BYTES`]. Fails if the thread can't start.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn on_own_stack<T: Send>(
    stack_bytes: usize,
    compile: impl FnOnce() -> T + Send,
) -> std::io::Result<T> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("WESL compiler".to_string())
            .stack_size(stack_bytes)
            .spawn_scoped(scope, compile)?;
        Ok(thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}

/// Runs `compile` on the caller's stack, since the web has no threads to give
/// it another. A shader within the limits can still overflow that one.
#[cfg(target_family = "wasm")]
pub(crate) fn on_own_stack<T: Send>(
    _stack_bytes: usize,
    compile: impl FnOnce() -> T + Send,
) -> std::io::Result<T> {
    Ok(compile())
}
