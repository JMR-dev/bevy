//! Scrolling, by hand. The random edits set scroll positions, but hardly ever on a node
//! that scrolls and has more in it than fits, so nothing moves there.

use bevy_math::{BVec2, Vec2};
use bevy_ui::{Overflow, Val};

use super::harness::{
    case::{assert_layouts_agree, built, change, spawn, tree_after},
    style::{Length, StyleChange},
    tree::{Edit, PartChange},
};

const SCROLLED: Vec2 = Vec2::new(40., 60.);

fn style(change: StyleChange) -> PartChange {
    PartChange::Style(change)
}

/// A size that is also the least a node takes. Or a child would shrink to fit, and leave
/// nothing to scroll.
fn square(side: f32) -> Vec<PartChange> {
    [
        Length::Width,
        Length::Height,
        Length::MinWidth,
        Length::MinHeight,
    ]
    .map(|field| style(StyleChange::Length(field, Val::Px(side))))
    .to_vec()
}

/// A scroll area of 100 px with a child of 500 px, and a second child that stays where it
/// is when the area scrolls.
fn scroll_area() -> Vec<Edit> {
    let mut area = square(100.);
    area.push(style(StyleChange::Overflow(Overflow::scroll())));
    let mut pinned = square(20.);
    pinned.push(PartChange::IgnoreScroll(Some(BVec2::TRUE)));
    vec![
        spawn(0, None, area),
        spawn(1, Some(0), square(500.)),
        spawn(2, Some(0), pinned),
    ]
}

/// The scroll position that layout from scratch gives the area after the edits.
fn scroll_position_after(edits: &[Edit]) -> Vec2 {
    let tree = tree_after(edits);
    let area = built(&tree).outcomes(&tree)[0].clone();
    area.map(|area| area.node.scroll_position)
        .unwrap_or_default()
}

#[test]
fn a_changed_scroll_position_moves_what_is_in_the_area() {
    let mut edits = scroll_area();
    edits.push(change(0, PartChange::Scroll(SCROLLED)));

    assert_eq!(scroll_position_after(&edits), SCROLLED);
    assert_layouts_agree(&edits);
}

#[test]
fn a_node_that_no_longer_ignores_scrolling_moves_with_the_area() {
    let mut edits = scroll_area();
    edits.push(change(0, PartChange::Scroll(SCROLLED)));
    edits.push(change(2, PartChange::IgnoreScroll(None)));

    assert_eq!(scroll_position_after(&edits), SCROLLED);
    assert_layouts_agree(&edits);
}
