//! Conditions for compiling code, and which of them held in a run.

use crate::source::compact;
use proc_macro2::TokenStream;
use std::collections::HashMap;
use syn::{punctuated::Punctuated, Meta, Token};

/// A condition such as `all(unix, not(feature = "a"))`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// One that isn't made of others, like `unix` or Bevy's `cfg::std`.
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

    /// Reads what is in the parentheses of `cfg(...)`.
    pub fn read(tokens: TokenStream) -> Self {
        match syn::parse2(tokens.clone()) {
            Ok(meta) => Self::from_meta(&meta),
            Err(_) => Self::Is(compact(tokens)),
        }
    }

    /// Recurses as deep as parentheses are nested, which parsing has limited.
    fn from_meta(meta: &Meta) -> Self {
        let parts = match meta {
            Meta::List(list) => {
                list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            }
            _ => Ok(Punctuated::new()),
        };
        let mut parts: Vec<_> = parts.iter().flatten().map(Self::from_meta).collect();
        let name = meta.path().get_ident().map(ToString::to_string);
        match (name.as_deref(), meta) {
            (Some("all"), Meta::List(_)) => Self::All(parts),
            (Some("any"), Meta::List(_)) => Self::Any(parts),
            (Some("not"), Meta::List(_)) if parts.len() == 1 => parts.remove(0).negated(),
            _ => {
                let name = compact(meta).replace('=', " = ");
                Self::Is(name.trim_start_matches("crate::").to_owned())
            }
        }
    }

    /// Holds if this one doesn't.
    pub fn negated(self) -> Self {
        Self::Not(Box::new(self))
    }

    /// One that nothing is known about, whatever a report says.
    pub fn unknown() -> Self {
        Self::Is(String::new())
    }
}

/// Which conditions held in the build that a report is from.
///
/// This is learned from the report, since it doesn't say. A crate's features
/// are its own, while everything else is the same for all crates.
#[derive(Debug, Default)]
pub struct Facts {
    /// `None` if there is evidence for both.
    values: HashMap<String, Option<bool>>,
    crate_name: String,
}

impl Facts {
    /// Turns to the conditions of this crate.
    pub fn enter(&mut self, crate_name: &str) {
        crate_name.clone_into(&mut self.crate_name);
    }

    /// Whether the condition held, if that is known.
    pub fn holds(&self, condition: &Condition) -> Option<bool> {
        match condition {
            Condition::Is(name) => self.values.get(&self.key(name)).copied().flatten(),
            Condition::Not(other) => self.holds(other).map(|holds| !holds),
            Condition::All(parts) => self.combine(parts, false).or_else(|| self.whole(condition)),
            Condition::Any(parts) => self.combine(parts, true).or_else(|| self.whole(condition)),
        }
    }

    /// What was learned about several conditions together.
    fn whole(&self, condition: &Condition) -> Option<bool> {
        let key = self.key(&format!("{condition:?}"));
        self.values.get(&key).copied().flatten()
    }

    /// The value of several conditions, of which one with the value `decisive`
    /// settles it.
    fn combine(&self, parts: &[Condition], decisive: bool) -> Option<bool> {
        let values: Vec<_> = parts.iter().map(|part| self.holds(part)).collect();
        if values.contains(&Some(decisive)) {
            Some(decisive)
        } else if values.contains(&None) {
            None
        } else {
            Some(!decisive)
        }
    }

    /// Notes that the condition held, or that it didn't.
    pub fn learn(&mut self, condition: &Condition, holds: bool) {
        match condition {
            // A run compiles a crate both with and without its tests.
            Condition::Is(name) if matches!(name.as_str(), "" | "test" | "doctest") => {}
            Condition::Is(name) => self.note(name, holds),
            Condition::Not(other) => self.learn(other, !holds),
            Condition::All(parts) if holds => self.learn_each(parts, true),
            Condition::Any(parts) if !holds => self.learn_each(parts, false),
            Condition::All(parts) | Condition::Any(parts) => {
                // One of them settled it. Which one is only clear if the others
                // are known not to.
                let mut open = parts.iter().filter(|part| self.holds(part) != Some(!holds));
                match (open.next(), open.next()) {
                    (Some(only), None) => self.learn(only, holds),
                    (None, _) => self.contradict(parts, holds),
                    _ => self.note(&format!("{condition:?}"), holds),
                }
            }
        }
    }

    /// Notes that one of the conditions has this value, though all of them are
    /// known to have the other one. Builds in one report rather differ in
    /// their features than in their target.
    fn contradict(&mut self, parts: &[Condition], holds: bool) {
        let has_feature = |part: &&Condition| is_of_crate(&format!("{part:?}"));
        let features: Vec<_> = parts.iter().filter(has_feature).cloned().collect();
        let blamed = if features.is_empty() {
            parts
        } else {
            &features
        };
        self.learn_each(blamed, holds);
    }

    fn note(&mut self, name: &str, holds: bool) {
        let value = self.values.entry(self.key(name)).or_insert(Some(holds));
        if *value != Some(holds) {
            *value = None;
        }
    }

    fn learn_each(&mut self, parts: &[Condition], holds: bool) {
        for part in parts {
            self.learn(part, holds);
        }
    }

    /// The name of a condition with evidence that it held and that it didn't.
    pub fn contradiction(&self) -> Option<&str> {
        let mut contradictions: Vec<_> = self
            .values
            .iter()
            .filter(|(key, value)| value.is_none() && !key.contains('('))
            .map(|(key, _)| key.split_once(": ").map_or(key.as_str(), |(_, name)| name))
            .collect();
        contradictions.sort_unstable();
        contradictions.first().copied()
    }

    fn key(&self, name: &str) -> String {
        if is_of_crate(name) {
            format!("{}: {name}", self.crate_name)
        } else {
            name.to_owned()
        }
    }
}

/// Whether a condition depends on a crate's features, itself or by an alias
/// like `cfg::std`.
fn is_of_crate(name: &str) -> bool {
    name.contains("feature") || name.contains("::")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Condition {
        Condition::read(text.parse().unwrap())
    }

    #[test]
    fn learns_what_a_condition_implies() {
        let mut facts = Facts::default();
        facts.learn(&read("all(unix, not(feature = \"a\"))"), true);
        facts.learn(&read("any(windows, target_os = \"macos\")"), false);
        let cases = [
            ("unix", Some(true)),
            ("feature = \"a\"", Some(false)),
            ("any(windows, unix)", Some(true)),
            ("all(unix, feature = \"b\")", None),
            ("all(windows, feature = \"b\")", Some(false)),
            ("not(target_os = \"macos\")", Some(true)),
        ];
        for (text, expected) in cases {
            assert_eq!(facts.holds(&read(text)), expected, "{text}");
        }
    }

    #[test]
    fn learns_one_part_only_if_the_others_are_known() {
        let mut facts = Facts::default();
        let both = read("all(unix, feature = \"a\")");
        facts.learn(&both, false);
        assert_eq!(facts.holds(&read("feature = \"a\"")), None);
        assert_eq!(facts.holds(&both), Some(false));
        facts.learn(&read("unix"), true);
        facts.learn(&both, false);
        assert_eq!(facts.holds(&read("feature = \"a\"")), Some(false));
    }

    #[test]
    fn features_belong_to_one_crate_and_the_rest_to_all() {
        let mut facts = Facts::default();
        facts.enter("a");
        facts.learn(&read("all(unix, feature = \"c\")"), true);
        facts.enter("b");
        assert_eq!(facts.holds(&read("unix")), Some(true));
        assert_eq!(facts.holds(&read("feature = \"c\"")), None);
    }

    #[test]
    fn contradicting_evidence_settles_nothing() {
        let mut facts = Facts::default();
        for holds in [true, false, true] {
            facts.learn(&read("feature = \"a\""), holds);
        }
        assert_eq!(facts.holds(&read("feature = \"a\"")), None);
        assert_eq!(facts.contradiction(), Some("feature = \"a\""));
    }

    #[test]
    fn a_contradiction_inside_a_condition_is_blamed_on_features() {
        let mut facts = Facts::default();
        facts.learn(&read("all(not(windows), feature = \"a\")"), true);
        // Also compiled, so another build had the feature off.
        facts.learn(&read("any(windows, not(feature = \"a\"))"), true);
        assert_eq!(facts.holds(&read("feature = \"a\"")), None);
        assert_eq!(facts.holds(&read("windows")), Some(false));
        assert_eq!(facts.contradiction(), Some("feature = \"a\""));
    }

    #[test]
    fn nothing_is_learned_about_tests() {
        let mut facts = Facts::default();
        facts.learn(&read("not(test)"), true);
        facts.learn(&read("any(test, feature = \"a\")"), true);
        assert_eq!(facts.holds(&read("test")), None);
        assert_eq!(facts.holds(&read("feature = \"a\"")), None);
    }
}
