//! The names the crates' own source asks a device for, read from disk.

use alloc::string::String;
use alloc::vec::Vec;
use std::fs;
use std::path::Path;

use super::lexer::{tokens, Placed, Token};
use crate::coverage::source::rust_files;

/// The functions that look a feature or extension up by its name.
const LOOKUPS: [&str; 2] = ["is_on", "has_enabled"];

/// The error variants that name the feature or extension a call lacks.
const REFUSALS: [&str; 3] = ["FeatureNotEnabled", "NeedsExtension", "NotEnabled"];

/// A name, and where it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) name: String,
    /// The file and line, for messages.
    pub(super) place: String,
}

/// What the source names.
#[derive(Debug, Default)]
pub(super) struct Names {
    /// The names passed to `FeatureSet::is_on`, which knows only features.
    pub(super) features_asked: Vec<Found>,
    /// The names passed to a lookup that knows extensions too.
    pub(super) asked: Vec<Found>,
    /// The one-word strings in constants, each with its constant's name.
    pub(super) constants: Vec<(String, Found)>,
    /// The names that refusals report.
    pub(super) reported: Vec<Found>,
    /// The lookups whose argument is neither a string nor a variable that
    /// can only hold names read elsewhere.
    pub(super) unreadable: Vec<String>,
}

impl Names {
    /// Reads the own code of this crate and of `bevy_vulkan`, which asks
    /// through the same lookup.
    pub(super) fn read() -> Self {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut names = Self::default();
        for (name, fewest_files) in [("bevy_vulkan_rhi", 100), ("bevy_vulkan", 10)] {
            let files = rust_files(&crates.join(name).join("src"));
            assert!(files.len() > fewest_files, "{name}: {} files", files.len());
            for path in files {
                let file = path.strip_prefix(crates).unwrap().to_string_lossy();
                names.parse(&file, &fs::read_to_string(&path).unwrap());
            }
        }
        names
    }

    /// Adds what `source`, the contents of `file`, names outside its tests.
    pub(super) fn parse(&mut self, file: &str, source: &str) {
        let mut tokens = tokens(source);
        let own = test_module(&tokens).unwrap_or(tokens.len());
        tokens.truncate(own);
        let file = File { name: file, tokens };
        for index in 0..file.tokens.len() {
            self.read_lookup(&file, index);
            self.read_constant(&file, index);
            self.read_refusal(&file, index);
        }
    }

    /// Reads the argument of the lookup at `index`, if one is called there.
    fn read_lookup(&mut self, file: &File<'_>, index: usize) {
        if !file.calls_one_of(index, &LOOKUPS) {
            return;
        }
        let is_method = index > 0 && file.tokens[index - 1].is_mark('.');
        let features_only = is_method && file.tokens[index].is_word("is_on");
        match file.asked(index) {
            Some(found) if features_only => self.features_asked.extend(found),
            Some(found) => self.asked.extend(found),
            None => self.unreadable.push(file.place(index)),
        }
    }

    /// Reads the strings of the constant declared at `index`, if one is.
    fn read_constant(&mut self, file: &File<'_>, index: usize) {
        let Some((name, value)) = file.constant(index) else {
            return;
        };
        let words = value
            .iter()
            .filter_map(|token| file.literal(token))
            .filter(|found| is_one_word(&found.name));
        self.constants
            .extend(words.map(|found| (name.into(), found)));
    }

    /// Reads the name the refusal made at `index` reports, if one is made
    /// there from a string.
    fn read_refusal(&mut self, file: &File<'_>, index: usize) {
        if !file.calls_one_of(index, &REFUSALS) {
            return;
        }
        if let [text] = file.argument(index + 1) {
            self.reported.extend(file.literal(text));
        }
    }
}

/// Whether `text` could be a feature's or an extension's name, as opposed
/// to a sentence.
fn is_one_word(text: &str) -> bool {
    let is_name_character = |character: char| character.is_ascii_alphanumeric() || character == '_';
    !text.is_empty() && text.chars().all(is_name_character)
}

/// Where the tokens of a file's `mod tests {` begin.
fn test_module(tokens: &[Placed]) -> Option<usize> {
    tokens.windows(3).position(|window| {
        window[0].is_word("mod") && window[1].is_word("tests") && window[2].is_mark('{')
    })
}

/// One file's tokens.
struct File<'a> {
    name: &'a str,
    tokens: Vec<Placed>,
}

impl File<'_> {
    fn place(&self, index: usize) -> String {
        alloc::format!("{}:{}", self.name, self.tokens[index].line)
    }

    /// `token` as a name found here, if it is a string.
    fn literal(&self, token: &Placed) -> Option<Found> {
        let Token::Text(text) = &token.token else {
            return None;
        };
        Some(Found {
            name: text.clone(),
            place: alloc::format!("{}:{}", self.name, token.line),
        })
    }

    /// Whether the token at `index` is one of `names` and is called, not
    /// declared.
    fn calls_one_of(&self, index: usize, names: &[&str]) -> bool {
        let is_named = names.iter().any(|name| self.tokens[index].is_word(name));
        let is_called = self
            .tokens
            .get(index + 1)
            .is_some_and(|next| next.is_mark('('));
        let is_declared = index > 0 && self.tokens[index - 1].is_word("fn");
        is_named && is_called && !is_declared
    }

    /// The tokens between the bracket at `open` and the one that closes it.
    fn argument(&self, open: usize) -> &[Placed] {
        let close = self.closing(open).unwrap_or(self.tokens.len());
        &self.tokens[open + 1..close]
    }

    /// The names the lookup called at `call` can be given, or `None` if
    /// its argument can't be read: it is neither a string nor a variable,
    /// dereferenced or not, that [`Self::bound`] can read.
    fn asked(&self, call: usize) -> Option<Vec<Found>> {
        let name = match self.argument(call + 1) {
            [only] => only,
            [star, name] if star.is_mark('*') => name,
            _ => return None,
        };
        match name.token {
            Token::Text(_) => Some(self.literal(name).into_iter().collect()),
            Token::Word(_) => self.bound(call, name),
            Token::Mark(_) => None,
        }
    }

    /// Where the bracket at `open` closes.
    fn closing(&self, open: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for (index, token) in self.tokens.iter().enumerate().skip(open) {
            match token.token {
                Token::Mark('(' | '[' | '{') => depth += 1,
                Token::Mark(')' | ']' | '}') => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 {
                return Some(index);
            }
        }
        None
    }

    /// Where the tokens from `start` up to the first `;` outside brackets
    /// begin and end, if a `=` outside brackets comes before them: the
    /// value of a declaration whose name is before `start`.
    fn value(&self, start: usize) -> Option<(usize, usize)> {
        let equals = self.next_outside(start, &['=', ';'])?;
        if !self.tokens[equals].is_mark('=') {
            return None;
        }
        let end = self.next_outside(equals + 1, &[';'])?;
        Some((equals + 1, end))
    }

    /// Where the first of `marks` outside brackets is, from `start`.
    fn next_outside(&self, start: usize, marks: &[char]) -> Option<usize> {
        let mut depth = 0_usize;
        for (index, token) in self.tokens.iter().enumerate().skip(start) {
            if depth == 0 && marks.iter().any(|mark| token.is_mark(*mark)) {
                return Some(index);
            }
            match token.token {
                Token::Mark('(' | '[' | '{') => depth += 1,
                Token::Mark(')' | ']' | '}') => depth = depth.checked_sub(1)?,
                _ => {}
            }
        }
        None
    }

    /// The name and the value's tokens of the `const` or `static` item
    /// declared at `index`, if one is. A generic parameter follows `<` or
    /// a comma, and isn't one.
    fn constant(&self, index: usize) -> Option<(&str, &[Placed])> {
        let token = &self.tokens[index];
        let is_item = token.is_word("const") || token.is_word("static");
        let is_parameter = index > 0
            && (self.tokens[index - 1].is_mark('<') || self.tokens[index - 1].is_mark(','));
        let Token::Word(name) = &self.tokens.get(index + 1)?.token else {
            return None;
        };
        if !is_item || is_parameter || !self.tokens.get(index + 2)?.is_mark(':') {
            return None;
        }
        let (start, end) = self.value(index + 3)?;
        Some((name, &self.tokens[start..end]))
    }

    /// The names the variable `name` can hold at the lookup at `call`, or
    /// `None` if they can't be read. One bound with `let` holds what it is
    /// bound to, which has to be a string. Any other is a parameter or part
    /// of a pattern, so its names are written where the function is called
    /// or in a constant, and are read there.
    fn bound(&self, call: usize, name: &Placed) -> Option<Vec<Found>> {
        let function = self.tokens[..call]
            .iter()
            .rposition(|token| token.is_word("fn"))
            .unwrap_or(0);
        let mut found = Vec::new();
        for index in function..call {
            let bound = index + 1 + usize::from(self.tokens[index + 1].is_word("mut"));
            if !self.tokens[index].is_word("let") || self.tokens[bound].token != name.token {
                continue;
            }
            let (start, end) = self.value(bound + 1)?;
            let [text] = &self.tokens[start..end] else {
                return None;
            };
            found.push(self.literal(text)?);
        }
        Some(found)
    }
}
