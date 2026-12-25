//! Conditions for compiling code.

use crate::source::compact;
use alloc::collections::BTreeSet;
use core::fmt;
use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::{
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    LitBool, LitStr, Meta, Token,
};

/// A condition such as `all(unix, not(feature = "a"))`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// One that isn't made of others, like `unix` or `feature="a"`.
    Is(String),
    /// Holds if the other one doesn't.
    Not(Box<Self>),
    /// Holds if all of these do.
    All(Vec<Self>),
    /// Holds if one of these does.
    Any(Vec<Self>),
}

impl Condition {
    /// Always holds.
    pub const ALWAYS: Self = Self::All(Vec::new());

    /// Reads what is in the parentheses of `cfg(...)`. Unknown if any part of it
    /// can't be read, such as a variable of a macro.
    pub fn read(tokens: TokenStream) -> Self {
        syn::parse2(tokens).unwrap_or_else(|_| Self::unknown())
    }

    /// Holds if all of these do, without nesting where none is needed.
    pub fn all(parts: Vec<Self>) -> Self {
        let mut flat = Vec::new();
        for part in parts {
            match part {
                Self::All(inner) => flat.extend(inner),
                part => flat.push(part),
            }
        }
        match flat.len() {
            1 => flat.remove(0),
            _ => Self::All(flat),
        }
    }

    /// Holds if this one doesn't.
    pub fn negated(self) -> Self {
        Self::Not(Box::new(self))
    }

    /// One that the sources don't tell, such as whether a macro keeps code.
    pub fn unknown() -> Self {
        Self::Is("?".to_owned())
    }

    /// Whether it holds in a build with these conditions, as rustc prints them.
    /// `None` if they don't tell, as for Bevy's `cfg::std`.
    pub fn holds(&self, build: &BTreeSet<String>) -> Option<bool> {
        let combine = |parts: &[Self], decisive: bool| {
            let values: Vec<_> = parts.iter().map(|part| part.holds(build)).collect();
            if values.contains(&Some(decisive)) {
                Some(decisive)
            } else if values.contains(&None) {
                None
            } else {
                Some(!decisive)
            }
        };
        match self {
            Self::Is(name) if name.contains(['?', ':', '(']) => None,
            Self::Is(name) => Some(name == "true" || build.contains(name)),
            Self::Not(other) => other.holds(build).map(|holds| !holds),
            Self::All(parts) => combine(parts, false),
            Self::Any(parts) => combine(parts, true),
        }
    }

    /// Whether it holds in tests only.
    pub fn needs_test(&self) -> bool {
        match self {
            Self::Is(name) => name == "test" || name == "doctest",
            Self::Not(_) => false,
            Self::All(parts) => parts.iter().any(Self::needs_test),
            Self::Any(parts) => !parts.is_empty() && parts.iter().all(Self::needs_test),
        }
    }
}

impl Parse for Condition {
    /// Recurses as deep as parentheses are nested, which `Source::parse` limits.
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(LitBool) {
            return Ok(Self::Is(input.parse::<LitBool>()?.value.to_string()));
        }
        let meta: Meta = input.parse()?;
        let list = match &meta {
            Meta::Path(path) => return Ok(Self::Is(compact(path))),
            Meta::NameValue(pair) => {
                // By its value, since `r"a"` is the same as `"a"`.
                let value: LitStr = syn::parse2(pair.value.to_token_stream())?;
                let name = compact(&pair.path);
                return Ok(Self::Is(format!("{name}=\"{}\"", value.value())));
            }
            Meta::List(list) => list,
        };
        let parts = || list.parse_args_with(Punctuated::<Self, Token![,]>::parse_terminated);
        let name = list.path.get_ident().map(ToString::to_string);
        Ok(match name.as_deref() {
            Some("all") => Self::all(parts()?.into_iter().collect()),
            Some("any") => Self::Any(parts()?.into_iter().collect()),
            Some("not") => {
                let mut parts = parts()?.into_iter();
                match (parts.next(), parts.next()) {
                    (Some(part), None) => part.negated(),
                    _ => return Err(input.error("`not` needs one condition")),
                }
            }
            _ => Self::Is(compact(&meta)),
        })
    }
}

impl Default for Condition {
    fn default() -> Self {
        Self::ALWAYS
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let join = |parts: &[Self]| {
            let parts: Vec<_> = parts.iter().map(ToString::to_string).collect();
            parts.join(", ")
        };
        match self {
            Self::Is(name) => write!(formatter, "{}", name.replace('=', " = ")),
            Self::Not(other) => write!(formatter, "not({other})"),
            Self::All(parts) => write!(formatter, "all({})", join(parts)),
            Self::Any(parts) => write!(formatter, "any({})", join(parts)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Condition {
        Condition::read(text.parse().unwrap())
    }

    #[test]
    fn conditions_are_looked_up_in_what_a_build_had() {
        let build = ["unix", "feature=\"a\"", "target_os=\"linux\""];
        let build = build.map(str::to_owned).into();
        let cases = [
            ("unix", Some(true)),
            ("feature = \"a\"", Some(true)),
            ("feature = \"b\"", Some(false)),
            ("true", Some(true)),
            ("false", Some(false)),
            ("not(windows)", Some(true)),
            ("all(unix, not(feature = \"a\"))", Some(false)),
            ("any(windows, target_os = \"linux\")", Some(true)),
            ("all()", Some(true)),
            ("any()", Some(false)),
            ("all(true, windows)", Some(false)),
            ("all(unix, false)", Some(false)),
            ("any(true, windows)", Some(true)),
            ("not(true)", Some(false)),
            ("all(unix, 5)", None),
            ("not(unix, windows)", None),
            ("unix windows", None),
            ("feature = r\"a\"", Some(true)),
            ("feature = r#\"a\"#", Some(true)),
            ("feature = \"\\x61\"", Some(true)),
            ("feature = b\"a\"", None),
            ("feature = 1", None),
            ("crate::cfg::std", None),
            ("all(crate::cfg::std, windows)", Some(false)),
            ("all(crate::cfg::std, unix)", None),
            ("target(os = \"linux\")", None),
        ];
        for (text, expected) in cases {
            assert_eq!(read(text).holds(&build), expected, "{text}");
        }
    }

    #[test]
    fn conditions_are_written_like_in_code() {
        let text = "any(not(windows), all(unix, feature = \"a\"))";
        assert_eq!(read(text).to_string(), text);
        let all = Condition::all(vec![Condition::ALWAYS, read("all(unix, test)"), read("a")]);
        assert_eq!(all.to_string(), "all(unix, test, a)");
        assert_eq!(Condition::all(vec![read("unix")]).to_string(), "unix");
    }
}
