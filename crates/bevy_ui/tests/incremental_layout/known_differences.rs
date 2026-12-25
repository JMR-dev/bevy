//! Where incremental layout is known to differ from layout from scratch, each as the fewest
//! edits. These tests pass for as long as the difference is there. When one fails, its
//! cause is gone, and so can be what the random runs do to stay clear of it: see the
//! module `known`, and `remove_text_and_image` in the module `world`.

use bevy_math::Vec2;
use bevy_ui::{
    prelude::{ImageNode, Text},
    Overflow, UiRect, Val,
};

use super::harness::{
    case::{built, change, followed, spawn, tree_after},
    style::{Edges, StyleChange},
    tree::{Content, Id, PartChange, Tree, IMAGE_SIZES},
    world::{Outcome, UiWorld},
};

fn style(change: StyleChange) -> PartChange {
    PartChange::Style(change)
}

fn outcome(world: &UiWorld, tree: &Tree, id: Id) -> Outcome {
    world.outcomes(tree)[id]
        .clone()
        .unwrap_or_else(|| panic!("node {id} is not a UI node"))
}

/// Clipping starts from the roots of the UI, so it never comes to a node that layout no
/// longer reaches, to take its clip away.
#[test]
fn a_node_that_leaves_the_ui_keeps_its_clip() {
    let (tree, incremental) = followed(&[
        spawn(
            0,
            None,
            vec![style(StyleChange::Overflow(Overflow::clip()))],
        ),
        spawn(1, Some(0), vec![]),
        // The child's parent is no UI node from here on.
        change(0, PartChange::RemoveNode),
    ]);
    let from_scratch = built(&tree);

    assert_eq!(outcome(&from_scratch, &tree, 1).clip, None);
    assert!(
        outcome(&incremental, &tree, 1).clip.is_some(),
        "The clip is gone now, so `known::keeps_its_clip` can go."
    );
}

/// Nothing takes an image's measure out of `ContentSize` when the image goes.
#[test]
fn a_removed_image_leaves_its_measure() {
    let image = IMAGE_SIZES[1].as_vec2();
    let (mut tree, mut incremental) =
        followed(&[spawn(0, None, vec![PartChange::Content(Content::Image(1))])]);
    assert_eq!(outcome(&incremental, &tree, 0).node.size, image);

    incremental.entity_mut(0).remove::<ImageNode>();
    incremental.update();
    tree.apply(&change(0, PartChange::Content(Content::None)));
    let from_scratch = built(&tree);

    assert_eq!(outcome(&from_scratch, &tree, 0).node.size, Vec2::ZERO);
    assert_eq!(
        outcome(&incremental, &tree, 0).node.size,
        image,
        "The measure goes with the image now, so `remove_text_and_image` can leave it alone."
    );
}

/// Nothing takes a text's measure out of `ContentSize` when the text goes.
#[test]
fn a_removed_text_leaves_its_measure() {
    let (mut tree, mut incremental) = followed(&[spawn(
        0,
        None,
        vec![
            PartChange::FontSize(16.),
            PartChange::Content(Content::Text("two words")),
        ],
    )]);
    let text = outcome(&incremental, &tree, 0).node.size;
    assert!(text.x > 0. && text.y > 0., "{text}");

    incremental.entity_mut(0).remove::<Text>();
    incremental.update();
    tree.apply(&change(0, PartChange::Content(Content::None)));
    let from_scratch = built(&tree);

    assert_eq!(outcome(&from_scratch, &tree, 0).node.size, Vec2::ZERO);
    assert_eq!(
        outcome(&incremental, &tree, 0).node.size,
        text,
        "The measure goes with the text now, so `remove_text_and_image` can leave it alone."
    );
}

/// Not a difference: both layouts panic, in a debug build. Taffy 0.16 asserts there that
/// what a node holds doesn't end before the node's origin. A percentage of a negative
/// width does, and the inner width of a node is negative if its padding and border, with
/// a percentage among them, come to more than the width that it was given.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "rect.left <= 0.0")]
fn layout_panics_on_percent_padding_in_a_node_narrower_than_its_edges() {
    let narrower_than_its_edges = vec![
        style(StyleChange::Edges(Edges::Padding, UiRect::all(Val::Px(8.)))),
        style(StyleChange::Edges(
            Edges::Border,
            UiRect::right(Val::Percent(5.)),
        )),
    ];
    let percent_padding = style(StyleChange::Edges(
        Edges::Padding,
        UiRect::all(Val::Percent(5.)),
    ));
    built(&tree_after(&[
        spawn(0, None, vec![]),
        spawn(1, Some(0), narrower_than_its_edges),
        spawn(2, Some(1), vec![percent_padding]),
    ]));
}
