//! What the random runs and the review of them found, and what has been fixed since, each
//! as the fewest edits.

use bevy_ui::{Overflow, UiTransform, Val, Val2};

use super::harness::{
    case::{assert_layouts_agree, spawn},
    style::{Length, StyleChange},
    tree::{Edit, PartChange},
};

fn shifted_ghost() -> Vec<PartChange> {
    vec![
        PartChange::Ghost(true),
        PartChange::Transform(UiTransform::from_translation(Val2::px(10., -5.))),
    ]
}

fn clipping() -> PartChange {
    PartChange::Style(StyleChange::Overflow(Overflow::clip()))
}

fn width(pixels: f32) -> PartChange {
    PartChange::Style(StyleChange::Length(Length::Width, Val::Px(pixels)))
}

/// Makes node 2 a child of node 0, which leaves that one's children as they are if node 2
/// was below a ghost of node 0 before: a ghost's children count as its parent's.
fn move_two_to_the_root() -> Edit {
    Edit::Move {
        node: 2,
        parent: Some(0),
        index: 0,
    }
}

/// Found by a random run. The node itself moved, but what is below it stayed where it
/// was, and kept a clip rect that is relative to the node's old place.
#[test]
fn a_node_moved_out_of_a_ghost_takes_its_descendants_along() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), shifted_ghost()),
        spawn(2, Some(1), vec![clipping()]),
        spawn(3, Some(2), vec![]),
        move_two_to_the_root(),
    ]);
}

/// The other way around was right before the fix, and is here to stay so: the ghost's own
/// children change, so it updates all that is below it.
#[test]
fn a_node_moved_into_a_ghost_takes_its_descendants_along() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), shifted_ghost()),
        spawn(2, Some(0), vec![clipping()]),
        spawn(3, Some(2), vec![]),
        Edit::Move {
            node: 2,
            parent: Some(1),
            index: 0,
        },
    ]);
}

/// Found by the review of the fix for the first case. The ghost doesn't move the node, but
/// keeps the root's clip away from it. Out of the ghost the node is clipped, and what is
/// below it has to be, too.
#[test]
fn a_node_moved_out_of_a_ghost_that_overrides_the_clip_passes_its_new_clip_on() {
    let unclipped_ghost = vec![PartChange::Ghost(true), PartChange::OverrideClip(true)];
    assert_layouts_agree(&[
        spawn(0, None, vec![clipping(), width(100.)]),
        spawn(1, Some(0), unclipped_ghost),
        spawn(2, Some(1), vec![]),
        spawn(3, Some(2), vec![]),
        move_two_to_the_root(),
    ]);
}
