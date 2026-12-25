//! Finds out from a report and its builds which pieces of code were compiled.

use crate::{
    lcov::Lines,
    source::{Piece, Source},
};
use alloc::collections::BTreeSet;

/// Whether a piece of code was compiled in the builds that a report is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// It wasn't.
    NotCompiled,
    /// Some builds may have compiled it, and the report can't tell its lines
    /// from those of the others.
    Unclear,
    /// It was, and its lines are right.
    Compiled,
}

/// Judges each piece by what held in each build of the crate.
pub fn judge(source: &Source, lines: &Lines, builds: &[BTreeSet<String>]) -> Vec<Verdict> {
    // Without any line, something kept the whole file out of the report.
    if lines.is_empty() {
        return vec![Verdict::NotCompiled; source.pieces.len()];
    }
    let pieces = source.pieces.iter();
    pieces.map(|piece| verdict(piece, lines, builds)).collect()
}

fn verdict(piece: &Piece, lines: &Lines, builds: &[BTreeSet<String>]) -> Verdict {
    let held = builds.iter().map(|build| piece.condition.holds(build));
    let held: Vec<_> = held.collect();
    if held.iter().all(|holds| *holds == Some(true)) {
        return Verdict::Compiled;
    }
    if held.iter().all(|holds| *holds == Some(false)) {
        return Verdict::NotCompiled;
    }
    let mut counts = (piece.span.first..=piece.span.last).map(|line| lines.contains_key(&line));
    // An expression around removed code gives all of its lines a count, also
    // those without code like the one with the condition.
    if piece.can_be_wrapped && counts.clone().all(|has_count| has_count) {
        return Verdict::Unclear;
    }
    if counts.any(|has_count| has_count) || held.contains(&Some(true)) {
        Verdict::Compiled
    } else {
        Verdict::NotCompiled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "fn a() {\n    #[cfg(unix)]\n    {\n        b();\n    }\n}\n";

    /// Judges the statement in `CODE` with counts for these lines, and builds
    /// of which each is for Unix or not.
    fn verdict_for(lines: &[usize], builds: &[bool]) -> Verdict {
        let source = Source::parse("crates/a/src/lib.rs", CODE).unwrap();
        let lines = lines.iter().map(|line| (*line, 1)).collect();
        let build = |is_unix: &bool| {
            let conditions = is_unix.then(|| "unix".to_owned());
            conditions.into_iter().collect()
        };
        let builds: Vec<_> = builds.iter().map(build).collect();
        judge(&source, &lines, &builds)[1]
    }

    #[test]
    fn if_all_builds_agree_the_lines_do_not_matter() {
        for lines in [&[1, 6][..], &[1, 4, 6], &[1, 2, 3, 4, 5, 6]] {
            assert_eq!(verdict_for(lines, &[true, true]), Verdict::Compiled);
            assert_eq!(verdict_for(lines, &[false, false]), Verdict::NotCompiled);
        }
    }

    #[test]
    fn if_they_differ_the_lines_have_to_come_from_the_code_itself() {
        let builds = [true, false];
        assert_eq!(verdict_for(&[1, 4, 6], &builds), Verdict::Compiled);
        assert_eq!(verdict_for(&[1, 2, 3, 4, 5, 6], &builds), Verdict::Unclear);
        // Compiled by one of them, and without anything to run.
        assert_eq!(verdict_for(&[1, 6], &builds), Verdict::Compiled);
    }

    #[test]
    fn a_file_without_lines_was_not_compiled() {
        assert_eq!(verdict_for(&[], &[true]), Verdict::NotCompiled);
    }
}
