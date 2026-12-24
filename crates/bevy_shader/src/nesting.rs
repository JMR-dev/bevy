//! Measures how deeply WGSL and WESL nest, before a compiler reads them.
//!
//! Shader compilers follow nesting by recursion, so a short shader that nests
//! deeply can overflow the stack. That ends the process, and can't be caught.

/// Upper bounds on how much of a shader depends on itself, by the kinds of
/// nesting compilers follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nesting {
    /// The most operators, brackets and members that can depend on each other
    /// in one statement.
    pub operators: u32,
    /// The most blocks, or other braces, inside each other.
    pub blocks: u32,
    /// How many declarations, directives and imports there are.
    pub declarations: u32,
    /// The most template lists inside each other in each declaration, added
    /// up. A `<` that nothing closes counts as one.
    pub templates: u32,
}

impl Nesting {
    /// Measures `code`, which must be free of comments, by [`blank_comments`].
    pub fn of(code: &str) -> Self {
        let mut nesting = Self::default();
        let mut chain = Chain::default();
        let mut open_blocks: u32 = 0;
        // The most template lists inside each other in this declaration.
        let mut templates: u32 = 0;
        let mut rest = code;
        while !rest.is_empty() {
            let (token, length) = next_token(rest);
            chain.read(token);
            nesting.operators = nesting.operators.max(chain.current.height);
            templates = templates.max(chain.current.templates());
            match token {
                Token::BlockStart => open_blocks += 1,
                Token::BlockEnd => open_blocks = open_blocks.saturating_sub(1),
                _ => {}
            }
            nesting.blocks = nesting.blocks.max(open_blocks);
            if open_blocks == 0 && matches!(token, Token::BlockEnd | Token::Semicolon) {
                nesting.declarations += 1;
                nesting.templates = nesting.templates.saturating_add(templates);
                templates = 0;
            }
            rest = &rest[length..];
        }
        nesting.templates = nesting.templates.saturating_add(templates);
        nesting
    }
}

/// What a piece of a shader does to the nesting around it.
#[derive(Clone, Copy)]
enum Token {
    Operator,
    Open,
    Close,
    Comma,
    Less,
    Greater,
    Semicolon,
    BlockStart,
    BlockEnd,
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
        [b';', ..] => (Token::Semicolon, 1),
        [b'{', ..] => (Token::BlockStart, 1),
        [b'}', ..] => (Token::BlockEnd, 1),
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
    /// How many there are in the levels around this one.
    unclosed_outside: u32,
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
            Token::Semicolon | Token::BlockStart | Token::BlockEnd => *self = Self::default(),
            Token::Other => {}
        }
    }

    fn open(&mut self) {
        self.current.height += 1;
        self.outer.push(self.current);
        self.current = Level {
            start: self.current.height,
            height: self.current.height,
            unclosed_outside: self.current.templates(),
            ..Level::default()
        };
    }

    fn close(&mut self) {
        let tallest = self.current.tallest.max(self.current.height);
        // Compilers refuse a bracket nothing opened.
        self.current = self.outer.pop().unwrap_or_default();
        self.current.height = tallest;
    }
}

impl Level {
    /// How many template lists the code being read may be in.
    fn templates(&self) -> u32 {
        self.unclosed_outside + self.unclosed
    }

    fn next_item(&mut self) {
        if self.unclosed == 0 {
            self.tallest = self.tallest.max(self.height);
            self.height = self.start;
        }
    }
}

/// WGSL or WESL with a space for each byte of its comments, so that everything
/// else stays where it was. What follows a comment or string that never ends is
/// left as it is, for the compiler to refuse.
pub fn blank_comments(source: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn assert_nesting(code: &str, operators: u32, blocks: u32, declarations: u32) {
        let found = Nesting::of(code);
        assert_eq!(found.operators, operators, "{code}");
        assert_eq!(found.blocks, blocks, "{code}");
        assert_eq!(found.declarations, declarations, "{code}");
    }

    #[test]
    fn operators_count_along_the_deepest_path() {
        assert_nesting("", 0, 0, 0);
        assert_nesting("a + b.c", 2, 0, 0);
        // Items of a list don't depend on each other.
        assert_nesting("f(a + a, b, c)", 2, 0, 0);
        assert_nesting("f((a), -(-b))", 4, 0, 0);
        // The commas here are inside a template list.
        assert_nesting("array<f32, 2 + 2>", 3, 0, 0);
        assert_nesting("a + a; a; a + a + a", 2, 0, 2);
    }

    #[test]
    fn blocks_and_declarations_are_counted() {
        assert_nesting("fn a() { { ; } { { } } } fn b() {}", 1, 3, 2);
        assert_nesting("import a::{b, c::{d}}; enable f16;", 0, 2, 3);
        assert_nesting("} } { }", 0, 1, 3);
    }

    #[test]
    fn the_deepest_template_list_of_each_declaration_counts() {
        let templates = |code| Nesting::of(code).templates;
        assert_eq!(templates("alias a = f32;"), 0);
        assert_eq!(
            templates("var a: array<vec2<f32>, 2>; var b: vec2<f32>;"),
            3
        );
        assert_eq!(templates("const a = b<(c<d>(1))>(2)"), 2);
        assert_eq!(
            templates("fn a() { let b = vec2<f32>(); let c = vec2<f32>(); }"),
            1
        );
    }

    #[test]
    fn strings_hold_no_code() {
        assert_nesting(r#"diagnostic("{ + ; \" {");"#, 1, 0, 1);
    }
}
