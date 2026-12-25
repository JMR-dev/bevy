//! What a lookup's variable can hold, read from the closure or the loop
//! that binds it.

use alloc::vec::Vec;

use super::lexer::{Placed, Token};
use super::source::{Asked, File, Found};

/// The keywords an array can follow. After any other word, `[` indexes.
const BEFORE_AN_ARRAY: [&str; 6] = ["break", "if", "in", "match", "return", "while"];

/// A closure or a `for` loop that binds a lookup's variable.
struct Binder {
    /// Where the chain starts that the variable's values come from, if
    /// it is one that [`File::chain_start`] follows.
    through: Option<usize>,
    /// Where the closure's or the loop's body starts.
    body: usize,
}

/// Whether `word` is written as a constant's name is: in capitals.
fn is_constant_name(word: &str) -> bool {
    let has_capital = word.chars().any(|character| character.is_ascii_uppercase());
    has_capital && !word.chars().any(char::is_lowercase)
}

impl File<'_> {
    /// What the variable `name` can hold at the lookup at `call`, or `None`
    /// if that can't be read.
    ///
    /// It can be read for the variable of a `for` loop, or of a closure
    /// passed to a method, that goes through a constant or through an
    /// array of strings written there, with nothing but methods without
    /// arguments in between. The variable must not be named again before
    /// the lookup, where it could be bound anew.
    ///
    /// So a parameter can't be read, nor a variable bound with `let` or
    /// in a `match`, nor one that goes through a call's result, a field
    /// or a local variable.
    pub(super) fn held(&self, call: usize, name: &Placed) -> Option<Asked> {
        let function = self.tokens[..call]
            .iter()
            .rposition(|token| token.is_word("fn"))
            .unwrap_or(0);
        let binder = self.binder(function, call, name)?;
        let body = self.tokens.get(binder.body..call)?;
        if body.iter().any(|token| token.token == name.token) {
            return None;
        }
        self.source(binder.through?)
    }

    /// The innermost closure or `for` loop around `call` that binds `name`,
    /// looking out as far as `function`.
    fn binder(&self, function: usize, call: usize, name: &Placed) -> Option<Binder> {
        let mut inside = call;
        // Ends: each turn moves `inside` to an earlier token.
        while let Some(open) = self.enclosing(function, inside) {
            let binder = match self.tokens[open].token {
                Token::Mark('(') => self.closure_binder(open, name),
                Token::Mark('{') => self.loop_binder(function, open, name),
                _ => None,
            };
            if binder.is_some() {
                return binder;
            }
            inside = open;
        }
        None
    }

    /// Where the innermost bracket opens that is still open at `inside`,
    /// looking back as far as `from`. For a closing bracket at `inside`,
    /// that is the one it closes.
    fn enclosing(&self, from: usize, inside: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for index in (from..inside).rev() {
            match self.tokens[index].token {
                Token::Mark(')' | ']' | '}') => depth += 1,
                Token::Mark('(' | '[' | '{') if depth == 0 => return Some(index),
                Token::Mark('(' | '[' | '{') => depth -= 1,
                _ => {}
            }
        }
        None
    }

    /// The closure that follows the bracket at `open`, if one does and has
    /// a parameter `name`. Its values can be followed only if the bracket
    /// is a method's.
    fn closure_binder(&self, open: usize, name: &Placed) -> Option<Binder> {
        let bar = open + 1 + usize::from(self.tokens.get(open + 1)?.is_word("move"));
        if !self.tokens.get(bar)?.is_mark('|') {
            return None;
        }
        let after_bar = &self.tokens[bar + 1..];
        let length = after_bar.iter().position(|token| token.is_mark('|'))?;
        let parameters = &after_bar[..length];
        if !parameters.iter().any(|token| token.token == name.token) {
            return None;
        }
        let dot = open
            .checked_sub(2)
            .filter(|dot| self.tokens[*dot].is_mark('.'));
        Some(Binder {
            through: dot.and_then(|dot| self.chain_start(dot)),
            body: bar + 1 + length + 1,
        })
    }

    /// The `for` loop whose body the bracket at `open` opens, if it opens
    /// one's and the loop's pattern has `name`. Its values can be followed
    /// only if a chain, borrowed or not, is all it goes through.
    fn loop_binder(&self, function: usize, open: usize, name: &Placed) -> Option<Binder> {
        let header = self.statement_start(function, open);
        if !self.tokens[header].is_word("for") {
            return None;
        }
        let pattern = &self.tokens[header + 1..open];
        let length = pattern.iter().position(|token| token.is_word("in"))?;
        let variables = &pattern[..length];
        if !variables.iter().any(|token| token.token == name.token) {
            return None;
        }
        let after_in = header + 1 + length + 1;
        let first = after_in + usize::from(self.tokens[after_in].is_mark('&'));
        Some(Binder {
            through: self.chain_start(open).filter(|start| *start == first),
            body: open + 1,
        })
    }

    /// Where the statement that reaches `before` starts: after the last
    /// `;`, brace or open bracket that isn't inside brackets, looking back
    /// as far as `from`.
    fn statement_start(&self, from: usize, before: usize) -> usize {
        let mut depth = 0_usize;
        for index in (from..before).rev() {
            match self.tokens[index].token {
                Token::Mark(')' | ']') => depth += 1,
                Token::Mark('(' | '[') if depth > 0 => depth -= 1,
                Token::Mark('(' | '[' | ';' | '{' | '}') if depth == 0 => return index + 1,
                _ => {}
            }
        }
        from
    }

    /// Where the chain starts that ends before `end`: at an array, or at a
    /// name that is neither a field nor called, which nothing but methods
    /// without arguments follow.
    fn chain_start(&self, end: usize) -> Option<usize> {
        let mut end = end;
        // Ends: each turn moves `end` to an earlier token.
        loop {
            let last = end.checked_sub(1)?;
            match self.tokens[last].token {
                Token::Mark(')') => end = self.method_without_arguments(last)?,
                Token::Mark(']') => {
                    let open = self.enclosing(0, last)?;
                    return self.is_array(open).then_some(open);
                }
                Token::Word(_) => {
                    let start = self.path_start(last);
                    let is_field = start > 0 && self.tokens[start - 1].is_mark('.');
                    return (!is_field).then_some(start);
                }
                _ => return None,
            }
        }
    }

    /// Where the `.` is of the method call that the bracket at `close`
    /// ends, if it ends one and the call has no arguments.
    fn method_without_arguments(&self, close: usize) -> Option<usize> {
        let dot = close.checked_sub(3)?;
        let is_method = self.tokens[dot].is_mark('.')
            && matches!(self.tokens[dot + 1].token, Token::Word(_))
            && self.tokens[dot + 2].is_mark('(');
        is_method.then_some(dot)
    }

    /// Whether the bracket at `open` starts an array, and doesn't index
    /// what is before it.
    fn is_array(&self, open: usize) -> bool {
        let Some(before) = open.checked_sub(1) else {
            return true;
        };
        match &self.tokens[before].token {
            Token::Word(word) => BEFORE_AN_ARRAY.contains(&word.as_str()),
            Token::Mark(mark) => ![')', ']', '?'].contains(mark),
            Token::Text(_) => false,
        }
    }

    /// Where the path starts that ends with the name at `last`, as
    /// `module::NAME` does at `module`.
    fn path_start(&self, last: usize) -> usize {
        let mut start = last;
        // Ends: each turn moves `start` three tokens back.
        while start >= 3 && self.is_path_step(start - 3) {
            start -= 3;
        }
        start
    }

    /// Where the path ends that starts at `first`, which is `first` itself
    /// for anything but a path of several names.
    fn path_end(&self, first: usize) -> usize {
        let mut end = first;
        // Ends: each turn moves `end` three tokens on, and the file ends.
        while self.is_path_step(end) {
            end += 3;
        }
        end
    }

    /// Whether the token at `index` is a name that `::` and another name
    /// follow.
    fn is_path_step(&self, index: usize) -> bool {
        let Some([name, colon, second_colon, next]) = self.tokens.get(index..index + 4) else {
            return false;
        };
        let is_name = |token: &Placed| matches!(token.token, Token::Word(_));
        is_name(name) && colon.is_mark(':') && second_colon.is_mark(':') && is_name(next)
    }

    /// What a variable takes its values from when the chain it goes
    /// through starts at `start`: the strings of an array written there,
    /// or a constant.
    fn source(&self, start: usize) -> Option<Asked> {
        let last = self.path_end(start);
        match &self.tokens[last].token {
            Token::Mark('[') => self.strings_in(last).map(Asked::Names),
            Token::Word(word) if is_constant_name(word) => Some(Asked::Constant(Found {
                name: word.clone(),
                place: self.place(last),
            })),
            _ => None,
        }
    }

    /// The strings of the array whose bracket opens at `open`, if it holds
    /// strings and nothing else.
    fn strings_in(&self, open: usize) -> Option<Vec<Found>> {
        let elements = self.argument(open).iter();
        let found: Option<Vec<Found>> = elements
            .filter(|token| !token.is_mark(','))
            .map(|token| self.literal(token))
            .collect();
        found.filter(|found| !found.is_empty())
    }
}
