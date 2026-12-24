//! Limits on WESL, so that no small shader takes the compiler very long, and
//! none overflows the stack. An overflow ends the process, and can't be caught.
//!
//! The WESL compiler follows nesting by recursion, without a limit. So it runs
//! on a thread with one of [`STACKS`], and what this module accepts needs less
//! than half of that. This is the most stack wesl 0.6 was seen to use for each
//! level on 64-bit Linux, in bytes:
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
//!
//! The web has no threads to give the compiler a stack of its own, so there the
//! limits are lower, to fit the one it has.

use alloc::borrow::Cow;
use core::cell::Cell;

use wesl::error::{Diagnostic, Error, ResolveError};
use wesl::syntax::ModulePath;
use wesl::Resolver;

use crate::hex_floats;
use crate::nesting::{blank_comments, Nesting};

/// A stack to compile WESL on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stack {
    #[cfg_attr(
        target_family = "wasm",
        expect(dead_code, reason = "no thread is started with it")
    )]
    pub(crate) bytes: usize,
    /// What the limits on nesting are divided by, so that the stack holds what
    /// they allow.
    pub(crate) divisor: u32,
}

/// The stacks WESL is compiled on, each if no thread can start with the one
/// before. Only what is used takes up memory, but all of it counts against
/// limits on address space or committed memory.
///
/// The limits here allow 11 MiB of operators, 5 MiB of blocks, 38 MiB of
/// declarations and 25 MiB for a token in a debug build.
#[cfg(not(target_family = "wasm"))]
pub(crate) const STACKS: &[Stack] = &[
    Stack {
        bytes: 128 << 20,
        divisor: 1,
    },
    Stack {
        bytes: 32 << 20,
        divisor: 4,
    },
];

/// The stack with room for the most. What it has no room for is refused for good.
pub(crate) const LARGEST_STACK: Stack = STACKS[0];

/// The one stack on the web, which is the caller's. This is its usual size, both
/// for the module and in the JavaScript engine.
#[cfg(target_family = "wasm")]
pub(crate) const STACKS: &[Stack] = &[Stack {
    bytes: 1 << 20,
    divisor: WEB_DIVISOR,
}];

/// The divisor on the web, where what it allows took less than half of either
/// stack in Node 26. Code that isn't optimized needs several times as much, and
/// debug assertions are the only hint at that.
#[cfg(target_family = "wasm")]
const WEB_DIVISOR: u32 = if cfg!(debug_assertions) {
    UNOPTIMIZED_WEB_DIVISOR
} else {
    2
};

#[cfg(any(target_family = "wasm", test))]
pub(crate) const UNOPTIMIZED_WEB_DIVISOR: u32 = 8;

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

/// Refuses source code that nests too deeply to compile on a stack with this
/// `divisor`. `others` is the total of the other modules of the same shader.
/// Returns the total with this one.
pub(crate) fn check_nesting(source: &str, others: Total, divisor: u32) -> Result<Total, String> {
    let max_beyond_ascii = MAX_BEYOND_ASCII / divisor as usize;
    let max_operators = MAX_OPERATORS / divisor;
    let max_blocks = MAX_BLOCKS / divisor;
    let max_declarations = MAX_DECLARATIONS / divisor;
    let code = blank_comments(source);
    if most_beyond_ascii(&code) > max_beyond_ascii {
        return Err(format!(
            "a name or blank space has over {max_beyond_ascii} characters beyond ASCII"
        ));
    }
    let nesting = Nesting::of(&code);
    if nesting.operators > max_operators {
        return Err(format!("a statement chains over {max_operators} operators"));
    }
    if nesting.blocks > max_blocks {
        return Err(format!("the shader has over {max_blocks} blocks nested"));
    }
    if nesting.loops > MAX_LOOPS {
        return Err(format!("the shader has over {MAX_LOOPS} loops nested"));
    }
    let declarations = nesting
        .templates
        .saturating_mul(TEMPLATE_COST)
        .saturating_add(nesting.declarations)
        .saturating_add(others.declarations);
    if declarations > max_declarations {
        return Err(format!(
            "the shader and its imports have over {max_declarations} declarations, \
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

/// A resolver that refuses modules by [`check_nesting`], and rewrites those with
/// hexadecimal floats. It adds up all it resolves, so each shader compiled needs
/// a new one.
pub(crate) struct LimitedResolver<R> {
    resolver: R,
    divisor: u32,
    total: Cell<Total>,
    needs_larger_stack: Cell<bool>,
}

impl<R> LimitedResolver<R> {
    /// A resolver for compiling on a stack with this `divisor`.
    pub(crate) fn new(resolver: R, divisor: u32) -> Self {
        Self {
            resolver,
            divisor,
            total: Cell::default(),
            needs_larger_stack: Cell::default(),
        }
    }

    /// Whether it refused a module that the largest stack has room for.
    pub(crate) fn needs_larger_stack(&self) -> bool {
        self.needs_larger_stack.get()
    }
}

impl<R: Resolver> Resolver for LimitedResolver<R> {
    fn resolve_source<'a>(&'a self, path: &ModulePath) -> Result<Cow<'a, str>, ResolveError> {
        let source = self.resolver.resolve_source(path)?;
        let refusal = |reason| {
            Diagnostic::from(Error::Custom(reason))
                .with_module_path(path.clone(), self.display_name(path))
        };
        let check = |divisor| check_nesting(&source, self.total.get(), divisor).map_err(refusal);
        let total = check(LARGEST_STACK.divisor)?;
        if let Err(refusal) = check(self.divisor) {
            self.needs_larger_stack.set(true);
            return Err(refusal.into());
        }
        self.total.set(total);
        let in_decimal = hex_floats::in_decimal(&source).map_err(refusal)?;
        Ok(in_decimal.map_or(source, Cow::Owned))
    }

    fn display_name(&self, path: &ModulePath) -> Option<String> {
        self.resolver.display_name(path)
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        self.resolver.canonical_path(path)
    }
}

/// Runs `compile` on a thread with the first of `stacks` that one can start
/// with, and gives it that stack's divisor. `stacks` should be [`STACKS`]. Fails
/// if no thread can start.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn on_own_stack<T: Send>(
    stacks: &[Stack],
    compile: impl Fn(u32) -> T + Sync,
) -> std::io::Result<T> {
    let mut result = Err(std::io::Error::other("there is no stack to try"));
    for stack in stacks {
        result = std::thread::scope(|scope| {
            let thread = std::thread::Builder::new()
                .name("WESL compiler".to_string())
                .stack_size(stack.bytes)
                .spawn_scoped(scope, || compile(stack.divisor))?;
            Ok(thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        });
        if result.is_ok() {
            break;
        }
    }
    result
}

/// Runs `compile` on the caller's stack, since the web has no threads to give
/// it another. It overflows if the caller has used most of it, or if the browser
/// or the app has a much smaller one than usual.
#[cfg(target_family = "wasm")]
pub(crate) fn on_own_stack<T: Send>(
    stacks: &[Stack],
    compile: impl Fn(u32) -> T + Sync,
) -> std::io::Result<T> {
    let stack = stacks
        .first()
        .ok_or_else(|| std::io::Error::other("there is no stack to try"))?;
    Ok(compile(stack.divisor))
}
