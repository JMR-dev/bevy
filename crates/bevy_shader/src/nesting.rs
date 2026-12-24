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
    /// The most `loop` blocks inside each other.
    pub loops: u32,
    /// How many declarations, directives and imports there are. Braces around
    /// declarations, as in WESL's `@if(a) { … }`, count as one more.
    pub declarations: u32,
    /// The most template lists inside each other in each declaration, added
    /// up. A `<` that nothing closes counts as one.
    pub templates: u32,
    /// How many bytes are read again by a compiler that, at each `<`, searches
    /// ahead for the end of a template list. It repeats the searches that start
    /// inside another, so each list around a byte doubles this.
    pub reread: u32,
}

impl Nesting {
    /// Measures `code`, which must be free of comments, by [`blank_comments`].
    pub fn of(code: &str) -> Self {
        let mut nesting = Self::default();
        let mut chain = Chain::default();
        let mut braces = Braces::default();
        let mut loops = Loops::default();
        let mut searches = Searches::default();
        // The most template lists inside each other in this declaration.
        let mut templates: u32 = 0;
        let mut rest = code;
        while !rest.is_empty() {
            let (token, length) = next_token(rest);
            chain.read(token);
            nesting.operators = nesting.operators.max(chain.current.height);
            templates = templates.max(chain.current.templates());
            searches.read(&rest[..length], chain.current.templates());
            let ends_declaration = braces.read(token);
            nesting.blocks = nesting.blocks.max(braces.open);
            loops.read(token);
            nesting.loops = nesting.loops.max(loops.open);
            if ends_declaration {
                nesting.declarations += 1;
                nesting.templates = nesting.templates.saturating_add(templates);
                templates = 0;
            }
            rest = &rest[length..];
        }
        nesting.templates = nesting.templates.saturating_add(templates);
        nesting.reread = searches.reread;
        nesting
    }
}

/// What a piece of a shader does to the nesting around it.
#[derive(Clone, Copy)]
enum Token {
    Operator,
    /// `&&` or `||`, which can't be in a template list outside brackets.
    Logical,
    Open,
    Close,
    Comma,
    Less,
    Greater,
    Semicolon,
    BlockStart,
    BlockEnd,
    /// Starts an attribute, whose name can be a keyword.
    At,
    /// `fn` or `struct`, whose braces hold no declarations.
    BodyKeyword,
    /// `loop`, before the block it repeats.
    Loop,
    /// Any other word or number.
    Word,
    Other,
}

/// The first token of `code`, which isn't empty, and its length.
fn next_token(code: &str) -> (Token, usize) {
    match code.as_bytes() {
        [b'"', ..] => (Token::Other, string_length(code).unwrap_or(code.len())),
        // Only a comment that never ends is left.
        [b'/', b'*', ..] => (Token::Other, code.len()),
        [b'&', b'&', ..] | [b'|', b'|', ..] => (Token::Logical, 2),
        [b'<', b'<' | b'=', ..] => (Token::Operator, 2),
        [b'<', ..] => (Token::Less, 1),
        // Closes at most one template list. The rest is a `>=` then.
        [b'>', b'>', b'=', ..] => (Token::Greater, 3),
        [b'>', ..] => (Token::Greater, 1),
        [b'(' | b'[', ..] => (Token::Open, 1),
        [b')' | b']', ..] => (Token::Close, 1),
        [b',', ..] => (Token::Comma, 1),
        [b';', ..] => (Token::Semicolon, 1),
        [b'{', ..] => (Token::BlockStart, 1),
        [b'}', ..] => (Token::BlockEnd, 1),
        [b'@', ..] => (Token::At, 1),
        [first, ..] if b"+-*/%~!&|^=.".contains(first) => (Token::Operator, 1),
        _ => next_word(code),
    }
}

/// The word `code` starts with, or else its first character, and the length.
fn next_word(code: &str) -> (Token, usize) {
    let length = code.find(|c| !is_in_word(c)).unwrap_or(code.len());
    match &code[..length] {
        "" => (Token::Other, code.chars().next().map_or(0, char::len_utf8)),
        "fn" | "struct" => (Token::BodyKeyword, length),
        "loop" => (Token::Loop, length),
        _ => (Token::Word, length),
    }
}

/// Whether words can hold `c`. All of Unicode past ASCII counts, except for
/// blank space, which could hide a keyword.
fn is_in_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && !is_blank(c))
}

/// Tells the braces around declarations from those of functions and structs.
#[derive(Default)]
struct Braces {
    /// How many are open.
    open: u32,
    /// How many of the open ones are around declarations. They are the outer ones.
    around_declarations: u32,
    /// Whether the declaration being read is a function or a struct.
    has_body: bool,
    /// Whether the next word names an attribute.
    after_at: bool,
    /// How many brackets are open. A keyword in them can only name a module.
    brackets: u32,
}

impl Braces {
    /// Reads a token, and returns whether it ends a declaration.
    fn read(&mut self, token: Token) -> bool {
        match token {
            Token::At => self.after_at = true,
            Token::Word | Token::Loop => self.after_at = false,
            Token::BodyKeyword => {
                self.has_body |= !self.after_at && self.brackets == 0;
                self.after_at = false;
            }
            Token::Open => self.brackets += 1,
            Token::Close => self.brackets = self.brackets.saturating_sub(1),
            Token::BlockStart => self.open(),
            Token::BlockEnd => self.close(),
            _ => {}
        }
        let ends_declaration = matches!(token, Token::BlockEnd | Token::Semicolon)
            && self.open == self.around_declarations;
        if ends_declaration {
            self.has_body = false;
        }
        ends_declaration
    }

    fn open(&mut self) {
        if self.open == self.around_declarations && !self.has_body {
            self.around_declarations += 1;
        }
        self.open += 1;
    }

    fn close(&mut self) {
        self.open = self.open.saturating_sub(1);
        self.around_declarations = self.around_declarations.min(self.open);
    }
}

/// Tells the blocks of loops from others.
#[derive(Default)]
struct Loops {
    /// How many are open.
    open: u32,
    /// For each open brace, whether it's of a loop.
    braces: Vec<bool>,
    /// Whether the next brace is of a loop.
    starts: bool,
}

impl Loops {
    fn read(&mut self, token: Token) {
        match token {
            Token::Loop => self.starts = true,
            Token::BlockStart => {
                self.open += u32::from(self.starts);
                self.braces.push(self.starts);
                self.starts = false;
            }
            Token::BlockEnd => {
                self.open -= u32::from(self.braces.pop().unwrap_or(false));
                self.starts = false;
            }
            Token::Semicolon => self.starts = false,
            _ => {}
        }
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
            Token::Logical => {
                self.current.height += 2;
                self.current.unclosed = 0;
            }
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
            Token::At | Token::BodyKeyword | Token::Loop | Token::Word | Token::Other => {}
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

/// Counts what is read again to find the ends of template lists.
#[derive(Default)]
struct Searches {
    reread: u32,
    /// How many searches go on after the last word or symbol.
    open: u32,
    /// How many read the last word or symbol. Before a search can end there, it
    /// has read the next one, too.
    reading: u32,
}

impl Searches {
    /// Reads a token. `open` is how many template lists it leaves open.
    fn read(&mut self, token: &str, open: u32) {
        let times = 1u32
            .checked_shl(open.max(self.reading))
            .map_or(u32::MAX, |times| times - 1);
        let length = u32::try_from(token.len()).unwrap_or(u32::MAX);
        self.reread = self.reread.saturating_add(times.saturating_mul(length));
        if !token.chars().all(is_blank) {
            self.reading = open.max(self.open);
            self.open = open;
        }
    }
}

/// Whether WGSL takes `c` for blank space.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200e}' | '\u{200f}')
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
        assert_nesting("import a::{b, c::{d}}; enable f16;", 0, 2, 4);
        assert_nesting("} } { }", 0, 1, 3);
    }

    #[test]
    fn declarations_in_braces_are_counted() {
        let declarations = |code| Nesting::of(code).declarations;
        // The braces count as one more.
        assert_eq!(declarations("@if(a) { alias b = f32; const c = 1; }"), 3);
        assert_eq!(declarations("@if(a) { @else { alias b = f32; } }"), 3);
        assert_eq!(declarations("{ fn a() { ; ; } struct b { c: d } }"), 3);
        // What functions and structs hold isn't declarations.
        assert_eq!(declarations("@if(a) fn b() { ; { ; } }"), 1);
        assert_eq!(declarations("@if(a) struct b { @c d: e }"), 1);
        // These are attributes, not functions or structs.
        assert_eq!(declarations("@fn { ; ; } @ struct { ; ; }"), 6);
        assert_eq!(declarations("@a(b) @fn_ { ; ; } @if(struct_) { ; ; }"), 6);
        // These are names of modules.
        assert_eq!(declarations("@if(!fn::a) { ; ; }"), 3);
        assert_eq!(declarations("@a((b), c[struct::d]) { ; ; }"), 3);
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
    fn each_template_list_doubles_what_is_read_in_it() {
        let reread = |code| Nesting::of(code).reread;
        assert_eq!(reread("a + b > c; d"), 0);
        // One search reads from the `<` to the `>`.
        assert_eq!(reread("a<b>"), 3);
        // The one for `b` runs again within the one for `a`.
        assert_eq!(reread("a<b<c>>"), 2 + 4 * 3);
        assert_eq!(reread("a<b,b<c"), 4 + 2 * 3);
        assert_eq!(reread("a<(b<c)"), 3 + 3 * 3);
        // Searches also read the next word, and the blank space before it.
        assert_eq!(reread("a<b;  cd ef"), 2 + 1 + 4);
        assert_eq!(reread("a<b> \u{2028} c d"), 3 + 6);
        assert_eq!(reread("a<b; /* never ends"), 2 + 1 + 14);
        // This closes one list, and compares with `>=`.
        assert_eq!(reread("a<b<c>>=1"), 2 + 6 * 3);
        assert_eq!(reread(&"a<".repeat(1_000)), u32::MAX);
    }

    #[test]
    fn logical_operators_end_template_lists() {
        let reread = |code| Nesting::of(code).reread;
        assert_eq!(reread("a<b&&c<d||e<f"), 5 + 5 + 2);
        // These are in brackets of their own.
        assert_eq!(reread("a<(b&&c)>"), 8);
    }

    #[test]
    fn loops_in_loops_are_counted() {
        let loops = |code| Nesting::of(code).loops;
        assert_eq!(loops("fn a() { while b { for (;;) { if c {} } } }"), 0);
        assert_eq!(loops("loop {} loop { if a { loop {} } }"), 2);
        assert_eq!(loops("loop { continuing { loop @a(b, c) {} } }"), 2);
        assert_eq!(loops("a;\u{2028}loop\u{85}{ é;\u{3000}loop {} }"), 2);
        assert_eq!(loops("looped { loop; {} }"), 0);
    }

    #[test]
    fn strings_hold_no_code() {
        assert_nesting(r#"diagnostic("{ + ; \" {");"#, 1, 0, 1);
    }
}
