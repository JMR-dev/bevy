//! What the random runs found and what has been fixed since, each as the fewest edits.

use bevy_ui::{Overflow, UiTransform, Val2};

use super::harness::{
    case::{assert_layouts_agree, spawn},
    style::StyleChange,
    tree::{Edit, PartChange},
};

fn shifted_ghost() -> Vec<PartChange> {
    vec![
        PartChange::Ghost(true),
        PartChange::Transform(UiTransform::from_translation(Val2::px(10., -5.))),
    ]
}

fn clipping() -> Vec<PartChange> {
    vec![PartChange::Style(StyleChange::Overflow(Overflow::clip()))]
}

/// Found by a random run. The node itself moved, but what is below it stayed where it
/// was, and kept a clip rect that is relative to the node's old place.
#[test]
fn a_node_moved_out_of_a_ghost_takes_its_descendants_along() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), shifted_ghost()),
        spawn(2, Some(1), clipping()),
        spawn(3, Some(2), vec![]),
        // A ghost's children count as its parent's, so the root has the same children as
        // before, and nothing but the node's own parent has changed.
        Edit::Move {
            node: 2,
            parent: Some(0),
            index: 0,
        },
    ]);
}

/// The other way around was right before the fix, and is here to stay so: the ghost's own
/// children change, so it updates all that is below it.
#[test]
fn a_node_moved_into_a_ghost_takes_its_descendants_along() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), shifted_ghost()),
        spawn(2, Some(0), clipping()),
        spawn(3, Some(2), vec![]),
        Edit::Move {
            node: 2,
            parent: Some(1),
            index: 0,
        },
    ]);
}
