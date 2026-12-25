//! Limits on shaders, so that no shader overflows a stack. An overflow ends
//! the process, and can't be caught.
//!
//! naga follows a shader's nesting by recursion. Its WGSL parser stops at 200
//! levels of brackets and blocks, but it reads chains like `a + a + a` or
//! `else if` in a loop, then recurses once a link to lower them. It has no
//! limit for SPIR-V files. So translation runs on a thread with one of
//! [`STACKS`], and what this module accepts needs less.
//! [`crate::shader_nesting`] limits the shader once it is parsed.
//!
//! This is the most stack naga 31 was seen to use for each level on 64-bit
//! Linux, in bytes:
//!
//! | Nesting                      | Debug  | Optimized |
//! | ---------------------------- | ------ | --------- |
//! | Operator, lowered            | 7,200  | 570       |
//! | `else if`, lowered           | 12,900 | 860       |
//! | Constant using a later one   | 740    | 330       |
//! | SPIR-V block, read           | 2,000  | 360       |
//! | SPIR-V type, made atomic     | 1,250  | 420       |
//! | SPIR-V access, made atomic   | 1,300  | 190       |
//! | Block, validated and written | 47,100 | 1,540     |

use alloc::format;
use alloc::string::String;

use bevy_shader::nesting::Nesting;

/// A stack to translate shaders on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stack {
    pub(crate) bytes: usize,
    /// What the limits on a shader's length and `else` branches are divided by,
    /// so that the stack holds what they allow.
    pub(crate) divisor: usize,
}

/// The stacks translation runs on, each if no thread can start with the one
/// before. They are over twice what the limits here allow a shader to use. Only
/// what is used takes up memory, but all of it counts against limits on address
/// space or committed memory.
///
/// The worst case is a SPIR-V file of [`MAX_SOURCE_BYTES`] that is one long
/// access chain, used atomically. Each step takes 4 bytes, the least anything
/// in SPIR-V can, and reading them all takes 325 MiB in a debug build. Nested
/// blocks and types take more bytes a level, and under 130 MiB. WGSL takes
/// less: [`MAX_ELSES`] take 52 MiB and [`MAX_CHAIN`] operators 8 MiB.
pub(crate) const STACKS: &[Stack] = &[
    Stack {
        bytes: 768 << 20,
        divisor: 1,
    },
    Stack {
        bytes: 192 << 20,
        divisor: 4,
    },
];

/// The longest shader, in bytes. Bevy's largest file is under 50 KB, so this
/// has room for 20 such files composed into one.
pub(crate) const MAX_SOURCE_BYTES: usize = 1 << 20;

/// The most operators, brackets and members that can depend on each other in
/// one WGSL statement.
const MAX_CHAIN: u32 = 1024;

/// The most `else` branches in one WGSL shader. How deep blocks can nest
/// limits a chain of them further, but naga has recursed through it by then.
const MAX_ELSES: usize = 4096;

/// The most values that a shader's constants stand for, and the most that naga
/// lists for a SPIR-V file beyond those in it. Each takes naga up to 250 bytes.
pub(crate) const MAX_VALUES: u64 = 1 << 21;

/// Refuses a shader of `bytes` that is too long for a stack with this
/// `divisor`.
pub(crate) fn check_size(bytes: usize, divisor: usize) -> Result<(), String> {
    let limit = MAX_SOURCE_BYTES / divisor;
    if bytes > limit {
        return Err(format!(
            "the shader has {bytes} bytes, and the limit is {limit}"
        ));
    }
    Ok(())
}

/// Refuses WGSL that would take naga too much stack to lower, of one with this
/// `divisor`. `code` must be free of comments, by
/// [`bevy_shader::nesting::blank_comments`].
pub(crate) fn check_chains(code: &str, divisor: usize) -> Result<(), String> {
    let max_elses = MAX_ELSES / divisor;
    if code.matches("else").count() > max_elses {
        return Err(format!("the shader has over {max_elses} else branches"));
    }
    // These need so little that every stack has room for them.
    if Nesting::of(code).operators > MAX_CHAIN {
        return Err(format!("a statement chains over {MAX_CHAIN} operators"));
    }
    Ok(())
}
