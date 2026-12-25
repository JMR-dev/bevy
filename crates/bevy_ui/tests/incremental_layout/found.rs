//! What the random runs and the review of them found, and what has been fixed since, each
//! as the fewest edits.

use bevy_text::FontSize;
use bevy_ui::{Display, Overflow, PositionType, UiRect, UiTransform, Val, Val2};

use super::harness::{
    case::{assert_layouts_agree, change, spawn},
    style::{Edges, Length, StyleChange},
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

fn style(change: StyleChange) -> PartChange {
    PartChange::Style(change)
}

fn hidden() -> PartChange {
    style(StyleChange::Display(Display::None))
}

fn out_of_flow() -> PartChange {
    style(StyleChange::Position(PositionType::Absolute))
}

/// Found by random runs. Rounding gets to a node that is out of flow through its
/// containing block's list of such nodes, which layout only fills for nodes that are
/// displayed. So this node kept the rounded layout, and the size, that it had before.
#[test]
fn a_node_that_is_out_of_flow_loses_its_size_when_it_is_hidden() {
    let border = style(StyleChange::Edges(Edges::Border, UiRect::all(Val::Px(8.))));
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), vec![out_of_flow(), border]),
        change(1, hidden()),
    ]);
}

/// The other end of the same fault. From scratch such a node had no rounded layout at
/// all, and so none of what comes from one, such as its scale factor.
#[test]
fn a_node_below_a_hidden_one_is_laid_out_when_it_goes_out_of_flow() {
    assert_layouts_agree(&[
        Edit::UiScale(2.),
        spawn(0, None, vec![hidden()]),
        spawn(1, Some(0), vec![]),
        change(1, out_of_flow()),
    ]);
}

/// What could be seen of it. Showing this node again leaves all layouts as they were
/// before rounding, so layout didn't round again, and without a rounded layout the node
/// got no place.
#[test]
fn an_empty_node_that_is_out_of_flow_gets_its_place_when_it_is_shown() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), vec![width(40.)]),
        spawn(2, Some(0), vec![]),
        spawn(3, Some(2), vec![hidden(), out_of_flow()]),
        change(3, style(StyleChange::Display(Display::Flex))),
    ]);
}

/// Found by random runs, once font sizes could depend on the viewport. The viewport
/// changed while this node had no `Node`, and with its `Node` back it kept the `EmSize`
/// of the old one.
#[test]
fn a_node_that_is_one_again_resolves_its_font_size_for_the_viewport_of_now() {
    assert_layouts_agree(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), vec![PartChange::FontSize(FontSize::Vw(3.))]),
        change(1, PartChange::RemoveNode),
        Edit::UiScale(0.5),
        change(1, PartChange::InsertNode(vec![])),
    ]);
}
