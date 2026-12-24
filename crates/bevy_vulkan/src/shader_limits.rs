//! Limits on shaders, so that no shader overflows a stack. An overflow ends
//! the process, and can't be caught.
//!
//! naga follows a shader's nesting by recursion. Its WGSL parser stops at 200
//! levels of brackets and blocks, but it reads chains like `a + a + a` or
//! `else if` in a loop, then recurses once a link to lower them. It has no
//! limit for SPIR-V files. So translation runs on a thread with
//! [`STACK_BYTES`] of stack, and what this module accepts needs less.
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

/// The stack translation runs on, over twice what the limits here allow a
/// shader to use. Only what is used takes up memory, but all of it counts
/// against a limit on address space or committed memory. Where it doesn't fit,
/// every shader is refused with an error.
///
/// The worst case is a SPIR-V file of [`MAX_SOURCE_BYTES`] that is one long
/// access chain, used atomically. Each step takes 4 bytes, the least anything
/// in SPIR-V can, and reading them all takes 325 MiB in a debug build. Nested
/// blocks and types take more bytes a level, and under 130 MiB. WGSL takes
/// less: [`MAX_ELSES`] take 52 MiB and [`MAX_CHAIN`] operators 8 MiB.
pub(crate) const STACK_BYTES: usize = 768 << 20;

/// The longest shader, in bytes. Bevy's largest file is under 50 KB, so this
/// has room for 20 such files composed into one.
pub(crate) const MAX_SOURCE_BYTES: usize = 1 << 20;

/// The most operators, brackets and members that can depend on each other in
/// one WGSL statement.
const MAX_CHAIN: u32 = 1024;

/// The most `else` branches in one WGSL shader. How deep blocks can nest
/// limits a chain of them further, but naga has recursed through it by then.
const MAX_ELSES: usize = 4096;

/// Refuses a shader of `bytes` that is too long.
pub(crate) fn check_size(bytes: usize) -> Result<(), String> {
    if bytes > MAX_SOURCE_BYTES {
        return Err(format!(
            "the shader has {bytes} bytes, and the limit is {MAX_SOURCE_BYTES}"
        ));
    }
    Ok(())
}

/// Refuses WGSL that would take naga too much stack to lower. `code` must be
/// free of comments, by [`bevy_shader::nesting::blank_comments`].
pub(crate) fn check_chains(code: &str) -> Result<(), String> {
    if code.matches("else").count() > MAX_ELSES {
        return Err(format!("the shader has over {MAX_ELSES} else branches"));
    }
    if Nesting::of(code).operators > MAX_CHAIN {
        return Err(format!("a statement chains over {MAX_CHAIN} operators"));
    }
    Ok(())
}
