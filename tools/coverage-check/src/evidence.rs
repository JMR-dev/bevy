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
    match (facts.holds(&piece.condition), has_lines(piece, lines)) {
        (Some(false), _) => Verdict::NotCompiled,
        (_, false) if piece.role != Role::Part => Verdict::NotCompiled,
        (Some(true), _) => Verdict::Compiled,
        (None, true) if !may_be_wrapped(piece, lines) => Verdict::Compiled,
        (None, _) => Verdict::Unclear,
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
