//! Runs edits through a world that lives through all of them, and compares its layout after
//! each with that of a world built from the tree.

use core::{
    any::Any,
    fmt::{self, Debug, Display, Formatter},
};
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::{
    known::keeps_its_clip,
    tree::{Edit, Id, Tree},
    world::{Outcome, UiWorld},
};

/// One part of a node's layout that two worlds don't agree on.
pub struct Difference {
    node: Id,
    part: &'static str,
    found: String,
    expected: String,
}

impl Display for Difference {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        writeln!(formatter, "node {}, {}", self.node, self.part)?;
        writeln!(formatter, "     found: {}", self.found)?;
        write!(formatter, "  expected: {}", self.expected)
    }
}

fn part_difference<T: Debug + PartialEq>(
    node: Id,
    part: &'static str,
    found: &T,
    expected: &T,
) -> Option<Difference> {
    (found != expected).then(|| Difference {
        node,
        part,
        found: format!("{found:?}"),
        expected: format!("{expected:?}"),
    })
}

fn node_difference(
    node: Id,
    found: &Option<Outcome>,
    expected: &Option<Outcome>,
) -> Option<Difference> {
    let (Some(found), Some(expected)) = (found, expected) else {
        return part_difference(node, "whether it is laid out", found, expected);
    };
    part_difference(node, "ComputedNode", &found.node, &expected.node)
        .or_else(|| {
            part_difference(
                node,
                "UiGlobalTransform",
                &found.transform,
                &expected.transform,
            )
        })
        .or_else(|| part_difference(node, "CalculatedClip", &found.clip, &expected.clip))
}

fn first_difference(found: &[Option<Outcome>], expected: &[Option<Outcome>]) -> Option<Difference> {
    assert_eq!(found.len(), expected.len(), "both are of the same tree");
    found
        .iter()
        .zip(expected)
        .enumerate()
        .find_map(|(node, (found, expected))| node_difference(node, found, expected))
}

/// What went wrong after one of the edits.
pub struct Failure {
    /// The place of that edit in the list.
    pub step: usize,
    pub report: String,
}

/// Rebuilds the scratch world from the tree, and says how the incremental world differs.
fn difference_from_scratch(
    tree: &Tree,
    incremental: &UiWorld,
    scratch: &mut UiWorld,
) -> Option<String> {
    scratch.rebuild(tree);
    scratch.update();
    let from_scratch = scratch.outcomes(tree);
    scratch.update();
    if let Some(difference) = first_difference(&scratch.outcomes(tree), &from_scratch) {
        return Some(format!(
            "Layout from scratch changed with a second update, {difference}"
        ));
    }
    let incremental = without_known_differences(tree, incremental.outcomes(tree));
    first_difference(&incremental, &from_scratch).map(|difference| {
        format!("Incremental layout differs from layout from scratch, {difference}")
    })
}

/// Takes out of the incremental world's layout what is known to be wrong in it.
fn without_known_differences(
    tree: &Tree,
    mut outcomes: Vec<Option<Outcome>>,
) -> Vec<Option<Outcome>> {
    for (id, outcome) in outcomes.iter_mut().enumerate() {
        if let Some(outcome) = outcome.as_mut().filter(|_| keeps_its_clip(tree, id)) {
            outcome.clip = None;
        }
    }
    outcomes
}

/// The scratch world is used again for each step. Says how it differs from a world that is new.
fn difference_from_new_world(tree: &Tree, scratch: &UiWorld) -> Option<String> {
    let mut new_world = UiWorld::new(tree);
    new_world.rebuild(tree);
    new_world.update();
    first_difference(&scratch.outcomes(tree), &new_world.outcomes(tree)).map(|difference| {
        format!(
            "Layout in the world for layout from scratch differs from a new world, {difference}"
        )
    })
}

/// The two worlds of a run, and the tree that both are to show.
struct Run {
    tree: Tree,
    incremental: UiWorld,
    scratch: UiWorld,
}

impl Run {
    fn new() -> Self {
        let tree = Tree::new();
        Self {
            incremental: UiWorld::new(&tree),
            scratch: UiWorld::new(&tree),
            tree,
        }
    }

    /// Applies one edit and updates, and says what is wrong with the layout then.
    fn step(&mut self, edit: &Edit) -> Option<String> {
        self.tree.apply(edit);
        self.incremental.apply(edit);
        self.incremental.assert_matches(&self.tree);
        self.incremental.update();
        difference_from_scratch(&self.tree, &self.incremental, &mut self.scratch)
    }
}

fn panic_message(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<&str>().copied();
    text.or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("with something that is not text")
}

/// An assertion of taffy 0.16.1 that fails in a debug build, from scratch too, where a
/// percentage is resolved against the inside of a node that is smaller than its own
/// padding and border. One tree that shows it is with the widths of padding and borders
/// in `style`. Another, on a target of 301 by 199 pixels at a scale of 1.5: a root, below
/// it a node of no height with a border, and below that a text whose height is 25%.
///
/// It is not what these tests look for, and they can't keep clear of every way to it.
const TAFFY_PANIC: &str =
    "rect.left <= 0.0 && rect.top <= 0.0 && rect.right >= 0.0 && rect.bottom >= 0.0";

/// Applies the edits in turn, each followed by an update, and stops where layout is wrong
/// or panics. A run that comes to the known panic in taffy ends there, without a failure.
pub fn first_failure(edits: &[Edit]) -> Option<Failure> {
    let mut run = Run::new();
    for (step, edit) in edits.iter().enumerate() {
        // A world that panicked is not used again, so it doesn't matter what state it is in.
        let report = match catch_unwind(AssertUnwindSafe(|| run.step(edit))) {
            Ok(report) => report,
            Err(panic) if panic_message(&*panic).contains(TAFFY_PANIC) => return None,
            Err(panic) => Some(format!("A panic: {}", panic_message(&*panic))),
        };
        if let Some(report) = report {
            return Some(Failure { step, report });
        }
    }
    let report = difference_from_new_world(&run.tree, &run.scratch)?;
    Some(Failure {
        step: edits.len().saturating_sub(1),
        report,
    })
}
