//! Sequences of edits that fail without a fix of upstream's, where the seeds that run by
//! default don't come to make one themselves.

use bevy_ui::{Overflow, Val};

use super::harness::{
    case::{assert_layouts_agree, change, spawn},
    style::{Length, StyleChange},
    tree::PartChange,
};

fn width(pixels: f32) -> PartChange {
    PartChange::Style(StyleChange::Length(Length::Width, Val::Px(pixels)))
}

/// The half of #26879 that is in `update_clipping`. The default seeds find the other
/// half, in the walk that computes geometry, and it takes seed 62 to find this one.
///
/// Nothing about the ghost changes here, nor about its parent, whose width is set. Clipping
/// has to walk through the ghost anyway: the node below it moves, and takes its clip rect
/// along.
#[test]
fn a_clip_below_a_ghost_follows_when_the_sibling_of_the_ghost_is_resized() {
    let clipping = PartChange::Style(StyleChange::Overflow(Overflow::clip()));
    assert_layouts_agree(&[
        spawn(0, None, vec![width(100.)]),
        spawn(1, Some(0), vec![width(10.)]),
        spawn(2, Some(0), vec![PartChange::Ghost(true)]),
        spawn(3, Some(2), vec![clipping]),
        spawn(4, Some(3), vec![]),
        change(1, width(20.)),
    ]);
}
