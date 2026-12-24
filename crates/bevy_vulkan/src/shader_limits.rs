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
use alloc::vec::Vec;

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
/// free of comments, by [`blank_comments`].
pub(crate) fn check_chains(code: &str) -> Result<(), String> {
    if code.matches("else").count() > MAX_ELSES {
        return Err(format!("the shader has over {MAX_ELSES} else branches"));
    }
    let mut chain = Chain::default();
    let mut rest = code;
    while !rest.is_empty() {
        let (token, length) = next_token(rest);
        chain.read(token);
        if chain.current.height > MAX_CHAIN {
            return Err(format!("a statement chains over {MAX_CHAIN} operators"));
        }
        rest = &rest[length..];
    }
    Ok(())
}

/// What a piece of WGSL does to the chain it is in.
#[derive(Clone, Copy)]
enum Token {
    Operator,
    Open,
    Close,
    Comma,
    Less,
    Greater,
    StatementEnd,
    Other,
}

/// The first token of `code`, which isn't empty, and its length.
fn next_token(code: &str) -> (Token, usize) {
    match code.as_bytes() {
        [b'"', ..] => (Token::Other, string_length(code).unwrap_or(code.len())),
        [b'<', b'<' | b'=', ..] => (Token::Operator, 2),
        [b'<', ..] => (Token::Less, 1),
        [b'>', ..] => (Token::Greater, 1),
        [b'(' | b'[', ..] => (Token::Open, 1),
        [b')' | b']', ..] => (Token::Close, 1),
        [b',', ..] => (Token::Comma, 1),
        [b';' | b'{' | b'}', ..] => (Token::StatementEnd, 1),
        [first, ..] if b"+-*/%~!&|^=.".contains(first) => (Token::Operator, 1),
        _ => (Token::Other, code.chars().next().map_or(1, char::len_utf8)),
    }
}

/// An upper bound on how deep the expression read so far nests.
#[derive(Default)]
struct Chain {
    current: Level,
    /// The levels around the current brackets.
    outer: Vec<Level>,
}

/// The chain within one pair of brackets, or outside them all.
#[derive(Clone, Copy, Default)]
struct Level {
    /// The height where the brackets opened.
    start: u32,
    /// The height of the list item being read.
    height: u32,
    /// The height of the tallest item before it.
    tallest: u32,
    /// How many `<` have no `>` yet. Any could have opened a template list,
    /// whose commas are inside an expression.
    unclosed: u32,
}

impl Chain {
    fn read(&mut self, token: Token) {
        match token {
            Token::Operator => self.current.height += 1,
            Token::Open => self.open(),
            Token::Close => self.close(),
            Token::Comma => self.current.next_item(),
            Token::Less => {
                self.current.height += 1;
                self.current.unclosed += 1;
            }
            Token::Greater => {
                self.current.height += 1;
                self.current.unclosed = self.current.unclosed.saturating_sub(1);
            }
            Token::StatementEnd => *self = Self::default(),
            Token::Other => {}
        }
    }

    fn open(&mut self) {
        self.current.height += 1;
        self.outer.push(self.current);
        self.current = Level {
            start: self.current.height,
            height: self.current.height,
            ..Level::default()
        };
    }

    fn close(&mut self) {
        let tallest = self.current.tallest.max(self.current.height);
        // naga refuses a bracket nothing opened.
        self.current = self.outer.pop().unwrap_or_default();
        self.current.height = tallest;
    }
}

impl Level {
    fn next_item(&mut self) {
        if self.unclosed == 0 {
            self.tallest = self.tallest.max(self.height);
            self.height = self.start;
        }
    }
}

/// WGSL with a space for each byte of its comments, so that everything else
/// stays where it was. What follows a comment or string that never ends is
/// left as it is, for naga to refuse.
pub(crate) fn blank_comments(source: &str) -> String {
    let mut code = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find(['/', '"']) {
        let (before, token) = rest.split_at(start);
        code.push_str(before);
        rest = token;
        let (is_comment, length) = match token.as_bytes() {
            [b'/', b'/', ..] => (true, Some(token.find(ends_line).unwrap_or(token.len()))),
            [b'/', b'*', ..] => (true, block_comment_length(token)),
            [b'"', ..] => (false, string_length(token)),
            _ => (false, Some(1)),
        };
        let Some(length) = length else {
            break;
        };
        if is_comment {
            code.extend(core::iter::repeat_n(' ', length));
        } else {
            code.push_str(&token[..length]);
        }
        rest = &token[length..];
    }
    code.push_str(rest);
    code
}

/// Whether WGSL ends a line, and a `//` comment, at `c`.
fn ends_line(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// The length of the block comment `text` starts with, and of those in it.
fn block_comment_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 1;
    let mut at = 2;
    while depth > 0 {
        match bytes.get(at..at + 2)? {
            b"/*" => {
                depth += 1;
                at += 2;
            }
            b"*/" => {
                depth -= 1;
                at += 2;
            }
            _ => at += 1,
        }
    }
    Some(at)
}

/// The length of the string `text` starts with, quotes included.
fn string_length(text: &str) -> Option<usize> {
    let mut escaped = false;
    let end = text.bytes().skip(1).position(|byte| {
        let ends = byte == b'"' && !escaped;
        escaped = byte == b'\\' && !escaped;
        ends
    })?;
    Some(end + 2)
}
