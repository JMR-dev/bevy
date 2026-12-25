//! Where incremental layout is known to differ from layout from scratch. The comparison
//! leaves this out, so that the random runs can find what isn't known yet. It has a test
//! of its own among the known differences, which fails once the difference is gone.

use super::tree::{Id, Tree};

/// Whether a node keeps a `CalculatedClip` that it should have lost.
///
/// Clipping starts from the roots of the UI, so it never comes to take the clip away from
/// a node that layout no longer reaches. See `a_node_that_leaves_the_ui_keeps_its_clip`.
pub fn keeps_its_clip(tree: &Tree, id: Id) -> bool {
    !tree.is_reached(id)
}
