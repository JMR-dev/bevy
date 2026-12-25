//! Finds out from one report which pieces of code were compiled.

use crate::{
    condition::Facts,
    lcov::Lines,
    source::{Piece, Role, Source},
};

/// What a report says about whether a piece of code was compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// It wasn't.
    NotCompiled,
    /// The report can't tell.
    Unclear,
    /// It was, and its lines are right.
    Compiled,
}

/// Learns which conditions held from pieces that nothing wraps.
pub fn learn(facts: &mut Facts, source: &Source, lines: &Lines) {
    // Whatever is inside code without lines says nothing by itself.
    let mut missing_until = 0;
    for piece in &source.pieces {
        if lines.is_empty() || piece.span.last <= missing_until {
            continue;
        }
        let has_lines = has_lines(piece, lines);
        if !has_lines {
            missing_until = piece.span.last;
        }
        if !may_be_wrapped(piece, lines) && (has_lines || piece.role != Role::Part) {
            facts.learn(&piece.condition, has_lines);
        }
    }
}

/// Judges each piece, and takes out the lines of those that weren't compiled
/// or might not have been.
pub fn judge(facts: &Facts, source: &Source, lines: &mut Lines) -> Vec<Verdict> {
    if lines.is_empty() {
        return vec![Verdict::NotCompiled; source.pieces.len()];
    }
    let mut outer = (0, Verdict::Compiled);
    let judge_piece = |piece: &Piece| {
        if piece.span.last <= outer.0 {
            return outer.1;
        }
        let verdict = verdict(facts, piece, lines);
        if verdict != Verdict::Compiled {
            outer = (piece.span.last, verdict);
            lines.retain(|line, _| !piece.span.contains(*line));
        }
        verdict
    };
    source.pieces.iter().map(judge_piece).collect()
}

fn verdict(facts: &Facts, piece: &Piece, lines: &Lines) -> Verdict {
    match (has_lines(piece, lines), facts.holds(&piece.condition)) {
        // What the report shows directly counts more than what was learned.
        (true, _) if !may_be_wrapped(piece, lines) => Verdict::Compiled,
        (false, _) if piece.role != Role::Part => Verdict::NotCompiled,
        (_, Some(true)) => Verdict::Compiled,
        (_, Some(false)) => Verdict::NotCompiled,
        (_, None) => Verdict::Unclear,
    }
}

fn has_lines(piece: &Piece, lines: &Lines) -> bool {
    let mut range = lines.range(piece.span.first..=piece.span.last);
    range.next().is_some()
}

/// Whether the piece's lines may come from an expression around it. A report
/// marks all lines of such an expression alike, also those of code that was
/// removed, and those without code like the one with the condition. So a line
/// that is missing or different comes from the piece itself.
fn may_be_wrapped(piece: &Piece, lines: &Lines) -> bool {
    let mut all = (piece.span.first..=piece.span.last).map(|line| lines.get(&line));
    let first = all.next().flatten();
    piece.role != Role::Whole && first.is_some() && all.all(|line| line == first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::condition::Condition;

    const CODE: &str = "fn a() {\n    #[cfg(unix)]\n    {\n        b();\n    }\n}\n";

    /// Judges the statement in `CODE` if only these lines were executed, and
    /// this is known about its condition.
    fn verdict_for(lines: &[usize], unix: Option<bool>) -> (Verdict, usize) {
        let source = Source::parse("crates/a/src/lib.rs", CODE).unwrap();
        let mut facts = Facts::default();
        if let Some(holds) = unix {
            facts.learn(&Condition::read("unix".parse().unwrap()), holds);
        }
        let mut lines: Lines = lines.iter().map(|line| (*line, 1)).collect();
        let verdicts = judge(&facts, &source, &mut lines);
        (verdicts[1], lines.len())
    }

    #[test]
    fn lines_of_its_own_prove_that_code_was_compiled() {
        for unix in [None, Some(true), Some(false)] {
            assert_eq!(verdict_for(&[1, 4, 6], unix), (Verdict::Compiled, 3));
        }
    }

    #[test]
    fn without_lines_it_was_not_compiled() {
        for unix in [None, Some(true), Some(false)] {
            assert_eq!(verdict_for(&[1, 6], unix), (Verdict::NotCompiled, 2));
        }
    }

    #[test]
    fn a_different_count_shows_that_code_has_lines_of_its_own() {
        let source = Source::parse("crates/a/src/lib.rs", CODE).unwrap();
        // As in Bevy, where a field's value holds a closure that runs often.
        let mut lines = Lines::from([(1, 54), (2, 54), (3, 54), (4, 89825), (5, 54), (6, 54)]);
        let mut facts = Facts::default();
        learn(&mut facts, &source, &lines);
        let unix = Condition::read("unix".parse().unwrap());
        assert_eq!(facts.holds(&unix), Some(true));
        let verdicts = judge(&Facts::default(), &source, &mut lines);
        assert_eq!(verdicts[1], Verdict::Compiled);
    }

    #[test]
    fn in_an_expression_that_is_marked_whole_the_condition_decides() {
        let all = [1, 2, 3, 4, 5, 6];
        assert_eq!(verdict_for(&all, None), (Verdict::Unclear, 2));
        assert_eq!(verdict_for(&all, Some(true)), (Verdict::Compiled, 6));
        assert_eq!(verdict_for(&all, Some(false)), (Verdict::NotCompiled, 2));
    }
}
