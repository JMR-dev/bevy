//! Limits how much memory naga takes to evaluate the constants of WGSL.
//!
//! When naga converts a constant or calculates with it, it writes out every value
//! the constant stands for, again for each use. Constants that hold copies of
//! others multiply: six that each hold 24 copies of the one before stand for
//! 190 million values, in 500 bytes. So this adds up what all constants in use
//! stand for before naga reads the shader. The sum can be too high, but not too
//! low.

use core::ops::Range;
use std::collections::HashMap;

use crate::shader_limits::MAX_VALUES;

/// How deep types and sizes may nest here. naga stops at 200 brackets.
const MAX_DEPTH: u32 = 200;

/// The most words and symbols in the size of an array that is worked out here.
const MAX_SIZE_TOKENS: usize = 1000;

/// Refuses WGSL whose constants stand for too many values. `code` must be free of
/// comments, by [`bevy_shader::nesting::blank_comments`].
pub(crate) fn check_constants(code: &str) -> Result<(), String> {
    let code = Code::of(tokens(code));
    if code.values(0..code.tokens.len()) > MAX_VALUES {
        return Err(format!(
            "the shader's constants stand for over {MAX_VALUES} values, or for arrays \
             whose size can't be told"
        ));
    }
    Ok(())
}

/// The words and symbols of `code`. All symbols are single characters, but for
/// those that start with a `<` that opens no template list.
fn tokens(code: &str) -> Vec<&str> {
    let is_in_word = |c: char| c.is_alphanumeric() || c == '_';
    // WGSL counts the last two as blank, and Unicode doesn't.
    let is_blank = |c: char| c.is_whitespace() || matches!(c, '\u{200e}' | '\u{200f}');
    let mut tokens = Vec::new();
    let mut rest = code.trim_start_matches(is_blank);
    while let Some(first) = rest.chars().next() {
        let length = if is_in_word(first) {
            rest.find(|c| !is_in_word(c)).unwrap_or(rest.len())
        } else if rest.starts_with("<<") || rest.starts_with("<=") {
            2
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(length);
        tokens.push(token);
        rest = after.trim_start_matches(is_blank);
    }
    tokens
}

/// For each token that opens a bracket or the template list of an `array`, where
/// the one is that closes it.
fn closing_tokens(tokens: &[&str]) -> HashMap<usize, usize> {
    let mut closing = HashMap::new();
    let mut open: Vec<usize> = Vec::new();
    for (at, &token) in tokens.iter().enumerate() {
        let innermost = open.last().map(|&open| tokens[open]);
        match token {
            "(" | "[" => open.push(at),
            // Directly in a template list, `<` can only open another.
            "<" if innermost == Some("<") || at > 0 && tokens[at - 1] == "array" => open.push(at),
            ">" if innermost == Some("<") => close(&mut open, at, &mut closing),
            ")" if innermost == Some("(") => close(&mut open, at, &mut closing),
            "]" if innermost == Some("[") => close(&mut open, at, &mut closing),
            ";" | "{" | "}" => open.clear(),
            _ => {}
        }
    }
    closing
}

fn close(open: &mut Vec<usize>, at: usize, closing: &mut HashMap<usize, usize>) {
    closing.extend(open.pop().map(|opened| (opened, at)));
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Constant,
    /// A struct or an alias.
    Type,
    /// Its value isn't known until a pipeline is made, so naga doesn't use it.
    Override,
}

/// A whole number, and what its type can hold. naga goes on with the lowest 32 bits
/// of what doesn't fit, so numbers that leave the range aren't known here. A number
/// without a type counts as an `i32`, which it can become at any point.
#[derive(Clone, Copy, PartialEq)]
struct Number {
    value: i64,
    least: i64,
    most: i64,
}

impl Number {
    fn signed(value: i64) -> Option<Self> {
        Self::between(value, i32::MIN.into(), i32::MAX.into())
    }

    fn unsigned(value: i64) -> Option<Self> {
        Self::between(value, 0, u32::MAX.into())
    }

    fn between(value: i64, least: i64, most: i64) -> Option<Self> {
        (least..=most)
            .contains(&value)
            .then_some(Self { value, least, most })
    }

    /// What comes out as `value` from this number and `other`, which must fit both.
    fn and(self, other: Self, value: i64) -> Option<Self> {
        Self::between(
            value,
            self.least.max(other.least),
            self.most.min(other.most),
        )
    }

    /// The number as the constant of a type that isn't known here, so it has to fit
    /// both kinds.
    fn of_any_type(self) -> Option<Self> {
        self.and(Self::signed(self.value)?, self.value)?
            .and(Self::unsigned(self.value)?, self.value)
    }
}

/// A declaration of a constant, a type or an override.
struct Definition {
    kind: Kind,
    /// The first token of the type it says a constant has.
    type_at: Option<usize>,
    /// Which tokens say what it is.
    code: Range<usize>,
}

/// What a name stands for. Constants in functions can share one, and then this has
/// the most of each.
#[derive(Default)]
struct Named {
    definitions: Vec<Definition>,
    /// How many values the constant stands for.
    values: u64,
    /// How many values the largest thing in it stands for that an index can pick.
    largest_element: u64,
    /// What the constant is, if it is a whole number.
    number: Option<Number>,
    /// The largest number that a constant with this name is, if all are known. Only
    /// good for a size that is nothing else, since other constants can grow when
    /// this one shrinks.
    largest_number: Option<i64>,
    /// How many elements the type has.
    elements: u64,
    /// Whether it is nothing but an override.
    is_override: bool,
}

/// WGSL, and what is declared in it.
struct Code<'a> {
    tokens: Vec<&'a str>,
    closing: HashMap<usize, usize>,
    names: Vec<Named>,
    /// Where in `names` each name is.
    indices: HashMap<&'a str, usize>,
}

impl<'a> Code<'a> {
    fn of(tokens: Vec<&'a str>) -> Self {
        let mut code = Self {
            closing: closing_tokens(&tokens),
            tokens,
            names: Vec::new(),
            indices: HashMap::new(),
        };
        let starts = code.declarations();
        for (count, &at) in starts.iter().enumerate() {
            let end = starts.get(count + 1).copied();
            let Some(definition) = code.definition(at..end.unwrap_or(code.tokens.len())) else {
                continue;
            };
            let next = code.names.len();
            let index = *code.indices.entry(code.tokens[at + 1]).or_insert(next);
            if index == next {
                code.names.push(Named::default());
            }
            code.names[index].definitions.push(definition);
        }
        for index in code.users_last() {
            code.evaluate(index);
        }
        code
    }

    fn token(&self, at: usize) -> &'a str {
        self.tokens.get(at).copied().unwrap_or("")
    }

    /// Where the keywords are that start a declaration of a constant, a type or an
    /// override. None of these can hold another.
    fn declarations(&self) -> Vec<usize> {
        let is_keyword = |at: &usize| {
            let is_attribute = *at > 0 && self.token(at - 1) == "@";
            let keywords = ["const", "alias", "struct", "override"];
            !is_attribute && keywords.contains(&self.token(*at))
        };
        (0..self.tokens.len()).filter(is_keyword).collect()
    }

    /// The definition in `declaration`, which reaches from its keyword to the next
    /// one. The name comes after the keyword. There is none if it isn't complete.
    fn definition(&self, declaration: Range<usize>) -> Option<Definition> {
        let name = declaration.start + 1;
        if name >= declaration.end {
            return None;
        }
        let (kind, start, end) = match self.token(declaration.start) {
            "const" => (Kind::Constant, "=", ";"),
            "alias" => (Kind::Type, "=", ";"),
            "struct" => (Kind::Type, "{", "}"),
            _ => {
                return Some(Definition {
                    kind: Kind::Override,
                    type_at: None,
                    code: name..name,
                });
            }
        };
        let find =
            |from: usize, wanted| (from..declaration.end).find(|at| self.token(*at) == wanted);
        let from = find(name + 1, start)? + 1;
        let code = from..find(from, end)?;
        Some(Definition {
            kind,
            type_at: (self.token(name + 1) == ":").then_some(name + 2),
            code,
        })
    }

    /// Which name the token at `at` is, if it refers to one. Members and what is
    /// just being declared have names of their own.
    fn index(&self, at: usize) -> Option<usize> {
        if at > 0 && matches!(self.token(at - 1), "." | "const" | "let") {
            return None;
        }
        self.indices.get(self.token(at)).copied()
    }

    fn named(&self, at: usize) -> Option<&Named> {
        self.index(at).map(|index| &self.names[index])
    }

    /// The indices of all names, each after those it uses. For ones that use
    /// themselves, which naga refuses, the order is arbitrary. Chains can be long,
    /// so this doesn't recurse.
    fn users_last(&self) -> Vec<usize> {
        let tokens_of = |index: usize| {
            let definitions = self.names[index].definitions.iter();
            definitions.flat_map(|definition| definition.code.clone())
        };
        let mut order = Vec::with_capacity(self.names.len());
        let mut is_seen = vec![false; self.names.len()];
        for start in 0..self.names.len() {
            if core::mem::replace(&mut is_seen[start], true) {
                continue;
            }
            // The names being followed, and what is left of their definitions.
            let mut path = vec![(start, tokens_of(start))];
            while let Some((user, tokens)) = path.last_mut() {
                let mut used = tokens.filter_map(|at| self.index(at));
                match used.find(|index| !is_seen[*index]) {
                    Some(index) => {
                        is_seen[index] = true;
                        path.push((index, tokens_of(index)));
                    }
                    None => {
                        order.push(*user);
                        path.pop();
                    }
                }
            }
        }
        order
    }

    /// Works out what a name stands for from the names its definitions use.
    fn evaluate(&mut self, index: usize) {
        let definitions = core::mem::take(&mut self.names[index].definitions);
        let mut numbers = Vec::new();
        let mut named = Named {
            is_override: definitions.iter().all(|other| other.kind == Kind::Override),
            ..Named::default()
        };
        for definition in definitions {
            let Definition {
                kind,
                type_at,
                code,
            } = definition;
            match kind {
                Kind::Constant => {
                    let values = self.values(code.clone());
                    let largest = self.largest_argument(code.clone()).unwrap_or(values);
                    named.values = named.values.max(values);
                    named.largest_element = named.largest_element.max(largest);
                    let number = self.number(code);
                    numbers.push(match type_at.map(|at| self.token(at)) {
                        None | Some("i32") => number,
                        Some("u32") => number.and_then(|number| Number::unsigned(number.value)),
                        Some(_) => number.and_then(Number::of_any_type),
                    });
                }
                Kind::Type => named.elements = named.elements.max(self.elements(code, 0)),
                Kind::Override => {}
            }
        }
        let values = numbers.iter().map(|number| Some((*number)?.value));
        let known: Option<Vec<i64>> = values.collect();
        named.largest_number = known.and_then(|known| known.into_iter().max());
        numbers.dedup();
        if let [number] = numbers[..] {
            named.number = number;
        }
        self.names[index] = named;
    }

    /// The most values naga could write out to evaluate `code` once.
    fn values(&self, code: Range<usize>) -> u64 {
        code.fold(0, |sum: u64, at| {
            sum.saturating_add(1).saturating_add(self.values_at(at))
        })
    }

    /// The values that the name at `at` stands for.
    fn values_at(&self, at: usize) -> u64 {
        if self.token(at) == "array" {
            return match self.closing.get(&(at + 1)) {
                Some(&end) if self.is_zero(end + 1) => self.elements(at..end + 1, 0),
                _ => 0,
            };
        }
        let Some(named) = self.named(at) else {
            return 0;
        };
        match self.token(at + 1) {
            "[" => named.largest_element,
            "(" if self.is_zero(at + 1) => named.elements.max(named.values),
            _ => named.values,
        }
    }

    /// Whether the tokens at `at` call a type without arguments, for its zero.
    fn is_zero(&self, at: usize) -> bool {
        self.token(at) == "(" && self.token(at + 1) == ")"
    }

    /// The values of the largest argument, if all of `code` is a call with some.
    fn largest_argument(&self, code: Range<usize>) -> Option<u64> {
        let mut open = code.start + 1;
        if self.token(open) == "<" {
            open = self.closing.get(&open)? + 1;
        }
        let close = *self.closing.get(&open)?;
        if self.token(open) != "(" || close + 1 != code.end {
            return None;
        }
        let arguments = self.arguments(open + 1..close).into_iter();
        arguments.map(|argument| self.values(argument)).max()
    }

    /// Splits `code` at the commas that aren't in brackets or template lists.
    fn arguments(&self, code: Range<usize>) -> Vec<Range<usize>> {
        let mut arguments = Vec::new();
        let mut start = code.start;
        let mut at = code.start;
        while at < code.end {
            if self.token(at) == "," {
                arguments.push(start..at);
                start = at + 1;
            }
            at = self.closing.get(&at).copied().unwrap_or(at) + 1;
        }
        if start < code.end {
            arguments.push(start..code.end);
        }
        arguments
    }

    /// The most elements a value of the type `code` has, or one with members of
    /// all types in it. `depth` is how many arrays it is in.
    fn elements(&self, code: Range<usize>, depth: u32) -> u64 {
        if depth > MAX_DEPTH {
            return u64::MAX;
        }
        let mut elements: u64 = 0;
        let mut at = code.start;
        while at < code.end {
            let list_end = self.closing.get(&(at + 1)).copied();
            if let (Some(end), "array") = (list_end, self.token(at)) {
                let arguments = self.arguments(at + 2..end);
                let base = arguments
                    .first()
                    .map_or(1, |base| self.elements(base.clone(), depth + 1));
                let size = arguments
                    .get(1)
                    .map_or(1, |size| self.array_size(size.clone()));
                elements = elements.saturating_add(base.saturating_mul(size));
                at = end + 1;
                continue;
            }
            let named = self.named(at).map_or(1, |named| named.elements.max(1));
            elements = elements.saturating_add(named);
            at += 1;
        }
        elements
    }

    /// The size of an array. That is the most there is if it can't be told.
    fn array_size(&self, code: Range<usize>) -> u64 {
        // Sizes can hold arrays with sizes, so reading long ones could take forever.
        if code.len() > MAX_SIZE_TOKENS {
            return u64::MAX;
        }
        let is_override = |at| self.named(at).is_some_and(|named| named.is_override);
        if code.clone().any(is_override) {
            return 1;
        }
        let size = match self.named(code.start) {
            Some(named) if code.len() == 1 => named.largest_number,
            _ => self.number(code).map(|number| number.value),
        };
        size.map_or(u64::MAX, |size| u64::try_from(size).unwrap_or(1))
    }

    /// The whole number that `code` is, if it can be told.
    fn number(&self, code: Range<usize>) -> Option<Number> {
        let mut at = code.start;
        let number = self.sum(&mut at, code.end, 0, 0)?;
        (at == code.end).then_some(number)
    }

    /// Calculates from `at` on, up to an operator that binds less than `lowest`.
    /// This recurses for operators that bind more, of which there are six levels,
    /// and `depth` counts the brackets it is in.
    fn sum(&self, at: &mut usize, end: usize, lowest: u32, depth: u32) -> Option<Number> {
        let mut left = self.operand(at, end, depth)?;
        while *at < end {
            // Tokens have single `>`, since template lists end with them.
            let operator = match self.token(*at) {
                ">" if self.token(*at + 1) == ">" => ">>",
                token => token,
            };
            let binding = match operator {
                "|" => 0,
                "^" => 1,
                "&" => 2,
                "<<" | ">>" => 3,
                "+" | "-" => 4,
                "*" | "/" | "%" => 5,
                _ => return None,
            };
            if binding < lowest {
                break;
            }
            *at += if operator == ">>" { 2 } else { 1 };
            let right = self.sum(at, end, binding + 1, depth)?;
            left = calculate(left, operator, right)?;
        }
        Some(left)
    }

    fn operand(&self, at: &mut usize, end: usize, depth: u32) -> Option<Number> {
        if *at >= end || depth > MAX_DEPTH {
            return None;
        }
        let start = *at;
        *at += 1;
        match self.token(start) {
            "-" => {
                let number = self.operand(at, end, depth + 1)?;
                number.and(number, -number.value)
            }
            "u32" => Number::unsigned(self.operand(at, end, depth + 1)?.value),
            "i32" => Number::signed(self.operand(at, end, depth + 1)?.value),
            "(" => {
                let close = *self.closing.get(&start)?;
                let number = self.sum(at, close, 0, depth + 1)?;
                let is_all = *at == close;
                *at = close + 1;
                is_all.then_some(number)
            }
            word if word.starts_with(|c: char| c.is_ascii_digit()) => whole_number(word),
            _ => self.named(start)?.number,
        }
    }
}

fn calculate(left: Number, operator: &str, right: Number) -> Option<Number> {
    let (a, b) = (left.value, right.value);
    let value = match operator {
        // What shifts by is of a type of its own.
        "<<" => {
            let shifted = a.checked_mul(1_i64.checked_shl(u32::try_from(b).ok()?)?)?;
            return left.and(left, shifted);
        }
        ">>" => {
            let shifted = a.checked_shr(u32::try_from(b).ok()?)?;
            return left.and(left, shifted);
        }
        "|" => a | b,
        "^" => a ^ b,
        "&" => a & b,
        "+" => a.checked_add(b)?,
        "-" => a.checked_sub(b)?,
        "*" => a.checked_mul(b)?,
        "/" => a.checked_div(b)?,
        _ => a.checked_rem(b)?,
    };
    left.and(right, value)
}

/// The number that `word` spells, with or without a suffix for its type.
fn whole_number(word: &str) -> Option<Number> {
    let digits = word.trim_end_matches(['i', 'u']);
    let hexadecimal = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"));
    let value = match hexadecimal {
        Some(digits) => i64::from_str_radix(digits, 16).ok()?,
        None => digits.parse().ok()?,
    };
    if word.ends_with('u') {
        Number::unsigned(value)
    } else {
        Number::signed(value)
    }
}
