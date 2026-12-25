//! Short ways to write a list of edits by hand, and to run it.

use super::{
    run::first_failure,
    tree::{Edit, Id, PartChange, Tree},
    world::UiWorld,
};

/// A new node with these changes, as the last child of `parent` or as a root.
pub fn spawn(id: Id, parent: Option<Id>, changes: Vec<PartChange>) -> Edit {
    Edit::Spawn {
        id,
        parent,
        index: usize::MAX,
        changes,
    }
}

pub fn change(node: Id, change: PartChange) -> Edit {
    Edit::Part { node, change }
}

/// Panics if incremental layout differs from layout from scratch after one of the edits.
pub fn assert_layouts_agree(edits: &[Edit]) {
    if let Some(failure) = first_failure(edits) {
        panic!("After edit {}: {}", failure.step + 1, failure.report);
    }
}

/// Panics unless the layouts differ after the last edit, and not before, with a report
/// that has all of `expected` in it.
pub fn assert_layouts_still_differ(edits: &[Edit], expected: &[&str]) {
    let Some(failure) = first_failure(edits) else {
        panic!(
            "The layouts agree now. If the cause is gone, the random runs no longer have to \
             stay clear of this: see the module `known`."
        );
    };
    assert_eq!(failure.step + 1, edits.len(), "{}", failure.report);
    for part in expected {
        assert!(failure.report.contains(part), "{}", failure.report);
    }
}

/// The tree that the edits leave, and a world that followed them with an update after each.
pub fn followed(edits: &[Edit]) -> (Tree, UiWorld) {
    let mut tree = Tree::new();
    let mut world = UiWorld::new(&tree);
    for edit in edits {
        tree.apply(edit);
        world.apply(edit);
        world.update();
    }
    (tree, world)
}

/// The tree that the edits leave.
pub fn tree_after(edits: &[Edit]) -> Tree {
    let mut tree = Tree::new();
    for edit in edits {
        tree.apply(edit);
    }
    tree
}

/// A new world with the tree's nodes, after one update.
pub fn built(tree: &Tree) -> UiWorld {
    let mut world = UiWorld::new(tree);
    world.rebuild(tree);
    world.update();
    world
}
