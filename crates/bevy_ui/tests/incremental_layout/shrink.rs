//! Makes a failing list of edits short enough to read.

use super::{known::are_welcome_in_turn, run::first_failure, tree::Edit};

/// Each try builds new worlds, so this bounds how long a failure takes to report.
const TRIES: usize = 400;

/// Runs the edits if there are tries left, and says whether they fail. Edits that lead
/// into a known difference don't count, or the report would be of that one.
fn still_fails(edits: &[Edit], tries: &mut usize) -> bool {
    if *tries == 0 || !are_welcome_in_turn(edits) {
        return false;
    }
    *tries -= 1;
    first_failure(edits).is_some()
}

/// Drops edits, and changes that nodes are spawned with, for as long as the rest still fails.
pub fn shrink(mut edits: Vec<Edit>) -> Vec<Edit> {
    let mut tries = TRIES;
    let mut chunk = edits.len().div_ceil(2);
    while chunk > 0 && tries > 0 {
        let dropped = drop_chunks(&mut edits, chunk, &mut tries);
        // Dropping single edits can make others droppable, so that size is tried again.
        if !(dropped && chunk == 1) {
            chunk /= 2;
        }
    }
    for edit in 0..edits.len() {
        drop_spawn_changes(&mut edits, edit, &mut tries);
    }
    edits
}

/// Tries to drop each run of `chunk` edits, and says whether one could go.
fn drop_chunks(edits: &mut Vec<Edit>, chunk: usize, tries: &mut usize) -> bool {
    let mut dropped = false;
    let mut start = 0;
    while start < edits.len() && *tries > 0 {
        let mut shorter = edits.clone();
        shorter.drain(start..(start + chunk).min(edits.len()));
        if still_fails(&shorter, tries) {
            *edits = shorter;
            dropped = true;
        } else {
            start += chunk;
        }
    }
    dropped
}

fn spawn_changes(edits: &[Edit], edit: usize) -> usize {
    match &edits[edit] {
        Edit::Spawn { changes, .. } => changes.len(),
        _ => 0,
    }
}

/// Tries to drop each change that the node of this edit is spawned with, last one first.
fn drop_spawn_changes(edits: &mut Vec<Edit>, edit: usize, tries: &mut usize) {
    for change in (0..spawn_changes(edits, edit)).rev() {
        let mut simpler = edits.clone();
        if let Edit::Spawn { changes, .. } = &mut simpler[edit] {
            changes.remove(change);
        }
        if still_fails(&simpler, tries) {
            *edits = simpler;
        }
    }
}
