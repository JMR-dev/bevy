//! Lengths that follow the viewport or the root font size, by hand. The random edits make
//! them, but few seeds change a viewport without its scale, or the root font size, while
//! a node that depends on it is there.

use bevy_math::{UVec2, Vec2};
use bevy_text::FontSize;
use bevy_ui::{BorderRadius, Val};

use super::harness::{
    case::{assert_layouts_agree, built, spawn, tree_after},
    style::{Length, StyleChange},
    tree::{Content, Edit, PartChange, Target},
    world::Outcome,
};

/// The first camera's target at half its size, and the same scale.
const HALF_THE_VIEWPORT: Edit = Edit::Target {
    camera: 0,
    target: Target {
        size: UVec2::new(400, 300),
        scale_factor: 1.,
    },
};

fn text(font_size: FontSize) -> Vec<PartChange> {
    vec![
        PartChange::FontSize(font_size),
        PartChange::Content(Content::Text("two words")),
    ]
}

/// What layout from scratch makes of node 0 after the edits.
fn from_scratch(edits: &[Edit]) -> Outcome {
    let tree = tree_after(edits);
    let node = built(&tree).outcomes(&tree)[0].clone();
    node.unwrap_or_else(|| panic!("node 0 is not a UI node"))
}

/// Checks that the last edit changes the size of node 0, and that the layouts agree.
fn assert_resized_alike(edits: &[Edit]) {
    let before = from_scratch(&edits[..edits.len() - 1]).node.size;
    let after = from_scratch(edits).node.size;
    assert_ne!(before, after);

    assert_layouts_agree(edits);
}

#[test]
fn a_text_in_rem_follows_the_root_font_size() {
    assert_resized_alike(&[spawn(0, None, text(FontSize::Rem(1.))), Edit::RemSize(32.)]);
}

#[test]
fn a_text_in_viewport_units_follows_the_viewport() {
    assert_resized_alike(&[spawn(0, None, text(FontSize::Vw(3.))), HALF_THE_VIEWPORT]);
}

#[test]
fn a_radius_in_viewport_units_follows_the_viewport() {
    let rounded = vec![
        PartChange::Style(StyleChange::Length(Length::Width, Val::Px(100.))),
        PartChange::Style(StyleChange::Length(Length::Height, Val::Px(100.))),
        PartChange::Style(StyleChange::BorderRadius(BorderRadius::all(Val::Vw(2.)))),
    ];
    let edits = [spawn(0, None, rounded), HALF_THE_VIEWPORT];

    let radius = from_scratch(&edits).node.border_radius;
    assert_eq!(radius.top_left, Vec2::splat(8.));
    assert_layouts_agree(&edits);
}
