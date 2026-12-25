//! Where incremental layout is known to differ from layout from scratch. The random runs
//! stay clear of these, so that they can find what isn't known yet. Each has a test of its
//! own among the known differences, which fails once the difference is gone.

use bevy_ui::{Display, PositionType};

use super::tree::{Edit, Id, Tree};

/// Whether the node, or one above it, is out of flow and not displayed.
///
/// Layout never rounds such a node, so from scratch its `ComputedNode` stays as it was
/// spawned, while a node that was laid out before keeps what it had. See
/// `a_hidden_node_that_is_out_of_flow_keeps_its_size`.
fn is_hidden_out_of_flow(tree: &Tree, id: Id) -> bool {
    let mut out_of_flow = false;
    for id in tree.with_ancestors(id) {
        let Some(node) = tree.node(id) else {
            return false;
        };
        let Some(style) = &node.parts.style else {
            // Layout doesn't get past an entity that isn't a UI node.
            return false;
        };
        if node.parts.ghost {
            // Layout ignores the style of a ghost.
            continue;
        }
        out_of_flow |= style.position_type == PositionType::Absolute;
        if out_of_flow && style.display == Display::None {
            return true;
        }
        if node.parts.fixed {
            // A fixed node is laid out as a root, whatever is above it.
            return false;
        }
    }
    false
}

fn is_clear(tree: &Tree) -> bool {
    !tree.ids().any(|id| is_hidden_out_of_flow(tree, id))
}

/// Whether the edit fits the tree and leaves it clear of the known differences.
pub fn is_welcome(tree: &Tree, edit: &Edit) -> bool {
    if !tree.accepts(edit) {
        return false;
    }
    let mut after = tree.clone();
    after.apply(edit);
    is_clear(&after)
}

/// Whether each edit is welcome to the tree that the edits before it leave.
pub fn are_welcome_in_turn(edits: &[Edit]) -> bool {
    let mut tree = Tree::new();
    for edit in edits {
        if !is_welcome(&tree, edit) {
            return false;
        }
        tree.apply(edit);
    }
    true
}

/// Whether a node keeps a `CalculatedClip` that it should have lost.
///
/// Clipping starts from the roots of the UI, so it never comes to take the clip away from
/// a node that layout no longer reaches. See `a_node_that_leaves_the_ui_keeps_its_clip`.
pub fn keeps_its_clip(tree: &Tree, id: Id) -> bool {
    !tree.is_reached(id)
}
