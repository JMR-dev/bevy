//! Splits Rust source into words, string literals and marks, which is as
//! much as reading names out of it takes.

use alloc::string::String;
use alloc::vec::Vec;

/// One piece of source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Token {
    /// An identifier, keyword or number.
    Word(String),
    /// A string literal of any kind, as the text between its quotes.
    Text(String),
    /// Any other character.
    Mark(char),
}

/// A token and the line it starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub(super) token: Token,
    pub(super) line: usize,
}

impl Placed {
    pub(super) fn is_word(&self, word: &str) -> bool {
        matches!(&self.token, Token::Word(own) if own == word)
    }

    pub(super) fn is_mark(&self, mark: char) -> bool {
        self.token == Token::Mark(mark)
    }
}

/// The tokens of `source`, without its comments and character literals.
pub(super) fn tokens(source: &str) -> Vec<Placed> {
    let mut tokens = Vec::new();
    let mut rest = source;
    let mut line = 1;
    // Ends: each turn takes at least one character off `rest`.
    while let Some(first) = rest.chars().next() {
        let (token, length) = next_token(rest, first);
        if let Some(token) = token {
            tokens.push(Placed { token, line });
        }
        line += rest[..length].matches('\n').count();
        rest = &rest[length..];
    }
    tokens
}

/// The token `rest` starts with, if it starts with one, and how much of
/// `rest` it or what stands in its place takes up. `first` is the first
/// character of `rest`.
fn next_token(rest: &str, first: char) -> (Option<Token>, usize) {
    if let Some(length) = blank_length(rest) {
        return (None, length);
    }
    if let Some((text, length)) = string_literal(rest) {
        return (Some(Token::Text(text.into())), length);
    }
    if first == '\'' {
        return (None, quote_length(rest));
    }
    if is_word_character(first) {
        let length = rest.find(|c| !is_word_character(c)).unwrap_or(rest.len());
        return (Some(Token::Word(rest[..length].into())), length);
    }
    (Some(Token::Mark(first)), first.len_utf8())
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The length of the white space or comment `rest` starts with, if any.
fn blank_length(rest: &str) -> Option<usize> {
    let to = |end: Option<usize>, closing: usize| end.map_or(rest.len(), |at| at + closing);
    if rest.starts_with("//") {
        return Some(to(rest.find('\n'), 0));
    }
    if rest.starts_with("/*") {
        return Some(to(rest.find("*/"), 2));
    }
    let blank = rest.len() - rest.trim_start().len();
    (blank > 0).then_some(blank)
}

/// The string literal `rest` starts with, whatever its prefix: the text
/// between its quotes, and the length of the whole literal.
fn string_literal(rest: &str) -> Option<(&str, usize)> {
    let unprefixed = rest.trim_start_matches(['b', 'c', 'r']);
    let prefix = &rest[..rest.len() - unprefixed.len()];
    let is_raw = prefix.ends_with('r');
    let unhashed = unprefixed.trim_start_matches('#');
    let hashes = &unprefixed[..unprefixed.len() - unhashed.len()];
    if prefix.len() > 2 || (!is_raw && !hashes.is_empty()) {
        return None;
    }
    let body = unhashed.strip_prefix('"')?;
    let text_length = if is_raw {
        body.find(&alloc::format!("\"{hashes}"))?
    } else {
        closing_quote(body)?
    };
    let quoted = 1 + text_length + 1;
    let length = prefix.len() + hashes.len() + quoted + hashes.len();
    Some((&body[..text_length], length))
}

/// Where the first `"` without a backslash before it is in `body`.
fn closing_quote(body: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, character) in body.char_indices() {
        if character == '"' && !escaped {
            return Some(at);
        }
        escaped = character == '\\' && !escaped;
    }
    None
}

/// The length of the character literal `rest` starts with, or of the `'`
/// that begins a lifetime.
fn quote_length(rest: &str) -> usize {
    let mut characters = rest.char_indices().skip(1);
    let Some((_, first)) = characters.next() else {
        return 1;
    };
    if first == '\\' {
        // The escaped character can be a quote itself, as in `'\''`.
        let closing = characters.skip(1).find(|(_, character)| *character == '\'');
        return closing.map_or(rest.len(), |(at, _)| at + 1);
    }
    match characters.next() {
        Some((at, '\'')) => at + 1,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn kinds(source: &str) -> Vec<Token> {
        tokens(source)
            .into_iter()
            .map(|placed| placed.token)
            .collect()
    }

    fn word(word: &str) -> Token {
        Token::Word(word.into())
    }

    fn text(text: &str) -> Token {
        Token::Text(text.into())
    }

    #[test]
    fn splits_words_strings_and_marks() {
        assert_eq!(
            kinds("device.is_on(\"rayQuery\")"),
            vec![
                word("device"),
                Token::Mark('.'),
                word("is_on"),
                Token::Mark('('),
                text("rayQuery"),
                Token::Mark(')'),
            ]
        );
    }

    #[test]
    fn reads_every_kind_of_string_literal() {
        let source =
            "c\"VK_KHR_swapchain\" b\"bytes\" r\"raw\" r#\"a \"quoted\" word\"# \"an \\\" escape\"";
        assert_eq!(
            kinds(source),
            vec![
                text("VK_KHR_swapchain"),
                text("bytes"),
                text("raw"),
                text("a \"quoted\" word"),
                text("an \\\" escape"),
            ]
        );
    }

    #[test]
    fn leaves_out_comments_and_character_literals() {
        let source = "a // is_on(\"x\")\n/* \"y\" */ b '\"' '\\'' 'c' &'static str \"z\"";
        assert_eq!(
            kinds(source),
            vec![
                word("a"),
                word("b"),
                Token::Mark('&'),
                word("static"),
                word("str"),
                text("z"),
            ]
        );
    }

    #[test]
    fn counts_lines_through_strings_and_comments() {
        let placed = tokens("a\n\"two\nlines\" /* one\nmore */ b // c\nd");
        let lines: Vec<_> = placed.iter().map(|placed| placed.line).collect();
        assert_eq!(lines, vec![1, 2, 4, 5]);
    }
}
