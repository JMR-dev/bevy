//! Random edits that fit a tree, from a seed.

use bevy_math::{BVec2, Rot2, UVec2, Vec2};
use bevy_text::FontSize;
use bevy_ui::{UiTransform, Val, Val2};

use super::{
    rng::Rng,
    style::{random_style_change, StyleChange},
    tree::{Content, Edit, Id, PartChange, Parts, Target, Tree, IMAGE_SIZES},
};

/// Small trees keep a run fast, and a failure readable.
const MOST_NODES: usize = 12;
const FEWEST_NODES: usize = 4;
/// Most proposals fit, so this many in a row fail only if something is wrong here.
const PROPOSALS: usize = 200;

const TEXTS: [&str; 3] = [
    "a",
    "two words",
    "a line that is long enough to wrap around",
];
/// A size in each kind of unit: layout has to follow the root font size and the viewport.
const FONT_SIZES: [FontSize; 5] = [
    FontSize::Px(10.),
    FontSize::Px(16.),
    FontSize::Px(24.),
    FontSize::Rem(1.2),
    FontSize::Vw(3.),
];

const SCROLLS: [Vec2; 6] = [
    Vec2::ZERO,
    Vec2::new(10., 0.),
    Vec2::new(0., 25.5),
    Vec2::new(40., 40.),
    // Further than anything scrolls, to be clamped.
    Vec2::new(5000., 5000.),
    Vec2::new(-5., -5.),
];

/// Two have the same scale: there only the size of the viewport changes.
const TARGETS: [Target; 5] = [
    Target {
        size: UVec2::new(800, 600),
        scale_factor: 1.,
    },
    Target {
        size: UVec2::new(640, 480),
        scale_factor: 1.,
    },
    Target {
        size: UVec2::new(320, 240),
        scale_factor: 2.,
    },
    Target {
        size: UVec2::new(301, 199),
        scale_factor: 1.5,
    },
    Target {
        size: UVec2::new(1024, 768),
        scale_factor: 1.25,
    },
];

/// The edits of a run: each fits the tree that the ones before it leave.
pub fn random_edits(seed: u64, count: usize) -> Vec<Edit> {
    let mut rng = Rng::new(seed);
    let mut tree = Tree::new();
    let mut edits = Vec::with_capacity(count);
    for _ in 0..count {
        let edit = random_edit(&mut rng, &tree);
        tree.apply(&edit);
        edits.push(edit);
    }
    edits
}

fn random_edit(rng: &mut Rng, tree: &Tree) -> Edit {
    for _ in 0..PROPOSALS {
        if let Some(edit) = propose(rng, tree).filter(|edit| tree.accepts(edit)) {
            return edit;
        }
    }
    panic!("no edit in {PROPOSALS} proposals fits {tree:?}");
}

fn propose(rng: &mut Rng, tree: &Tree) -> Option<Edit> {
    let nodes = tree.ids().count();
    if nodes < FEWEST_NODES {
        return Some(spawn(rng, tree));
    }
    match rng.below(100) {
        0..=7 if nodes < MOST_NODES => Some(spawn(rng, tree)),
        8..=12 => Some(Edit::Despawn(random_node(rng, tree)?)),
        13..=24 => random_move(rng, tree),
        25..=92 => {
            let node = random_node(rng, tree)?;
            let change = random_part_change(rng, &tree.node(node)?.parts);
            Some(Edit::Part { node, change })
        }
        93..=96 => Some(Edit::Target {
            camera: rng.below(2),
            target: rng.pick(&TARGETS),
        }),
        97..=98 => Some(Edit::UiScale(rng.pick(&[1., 2., 0.5, 1.5]))),
        _ => Some(Edit::RemSize(rng.pick(&[20., 16., 32.]))),
    }
}

fn random_node(rng: &mut Rng, tree: &Tree) -> Option<Id> {
    let ids: Vec<Id> = tree.ids().collect();
    (!ids.is_empty()).then(|| rng.pick(&ids))
}

/// A place among the children of a random node, or among the roots.
fn random_place(rng: &mut Rng, tree: &Tree) -> (Option<Id>, usize) {
    let parent = random_node(rng, tree).filter(|_| rng.chance(85));
    let siblings = parent
        .and_then(|parent| tree.node(parent))
        .map_or(0, |parent| parent.children.len());
    (parent, rng.below(siblings + 1))
}

fn spawn(rng: &mut Rng, tree: &Tree) -> Edit {
    let (parent, index) = random_place(rng, tree);
    Edit::Spawn {
        id: tree.slots(),
        parent,
        index,
        changes: random_spawn_changes(rng),
    }
}

/// Either gives a new place among the same siblings, a new parent, or none.
fn random_move(rng: &mut Rng, tree: &Tree) -> Option<Edit> {
    let node = random_node(rng, tree)?;
    let (mut parent, mut index) = random_place(rng, tree);
    let siblings = tree.node(node)?.parent.and_then(|parent| tree.node(parent));
    if let Some(siblings) = siblings.filter(|_| rng.chance(40)) {
        parent = tree.node(node)?.parent;
        index = rng.below(siblings.children.len());
    }
    Some(Edit::Move {
        node,
        parent,
        index,
    })
}

/// Changes that a node is spawned with. A few entities come without a `Node`.
fn random_spawn_changes(rng: &mut Rng) -> Vec<PartChange> {
    if rng.chance(4) {
        return vec![PartChange::RemoveNode];
    }
    let mut parts = Parts::default();
    let mut changes = Vec::new();
    for _ in 0..rng.below(6) {
        let change = random_part_change(rng, &parts);
        // A node isn't taken apart in the edit that makes it.
        if matches!(change, PartChange::RemoveNode) {
            continue;
        }
        change.apply(&mut parts);
        changes.push(change);
    }
    changes
}

/// A change that fits the parts. Markers and optional components are as likely to go as to come.
fn random_part_change(rng: &mut Rng, parts: &Parts) -> PartChange {
    if parts.style.is_none() {
        return PartChange::InsertNode(random_style_changes(rng));
    }
    match rng.below(68) {
        0..=27 => PartChange::Style(random_style_change(rng)),
        28..=30 => PartChange::RemoveNode,
        31..=33 => PartChange::Ghost(!parts.ghost),
        34..=36 => PartChange::Fixed(!parts.fixed),
        37..=39 => PartChange::OverrideClip(!parts.override_clip),
        40..=41 => PartChange::SecondCamera(!parts.second_camera),
        42..=45 => PartChange::Outline(random_outline(rng, parts)),
        46..=48 => PartChange::Rounding(random_rounding(rng, parts)),
        49..=51 => PartChange::IgnoreScroll(random_ignore_scroll(rng, parts)),
        52..=57 => PartChange::Scroll(rng.pick(&SCROLLS)),
        58..=61 => PartChange::Transform(random_transform(rng)),
        62..=63 => PartChange::FontSize(rng.pick(&FONT_SIZES)),
        _ => PartChange::Content(random_content(rng, parts)),
    }
}

fn random_style_changes(rng: &mut Rng) -> Vec<StyleChange> {
    (0..rng.below(4))
        .map(|_| random_style_change(rng))
        .collect()
}

fn random_outline(rng: &mut Rng, parts: &Parts) -> Option<(Val, Val)> {
    if parts.outline.is_some() && rng.chance(50) {
        return None;
    }
    let width = rng.pick(&[Val::Px(1.), Val::Px(3.5), Val::Percent(10.)]);
    let offset = rng.pick(&[Val::Px(0.), Val::Px(2.), Val::Px(-3.)]);
    Some((width, offset))
}

fn random_rounding(rng: &mut Rng, parts: &Parts) -> Option<bool> {
    if parts.rounding.is_some() && rng.chance(50) {
        return None;
    }
    Some(rng.chance(30))
}

fn random_ignore_scroll(rng: &mut Rng, parts: &Parts) -> Option<BVec2> {
    if parts.ignore_scroll.is_some() && rng.chance(50) {
        return None;
    }
    Some(rng.pick(&[
        BVec2::TRUE,
        BVec2::new(true, false),
        BVec2::new(false, true),
    ]))
}

fn random_transform(rng: &mut Rng) -> UiTransform {
    match rng.below(6) {
        0 => UiTransform::IDENTITY,
        1 => UiTransform::from_translation(Val2::px(10., -5.)),
        2 => UiTransform::from_translation(Val2::percent(50., 25.)),
        3 => UiTransform::from_scale(Vec2::new(0.5, 2.)),
        4 => UiTransform::from_rotation(Rot2::degrees(30.)),
        // Nothing can be seen through a node that is scaled to nothing.
        _ => UiTransform::from_scale(Vec2::new(0., 1.)),
    }
}

/// Text needs a font size, so a node without one gets other content.
fn random_content(rng: &mut Rng, parts: &Parts) -> Content {
    match rng.below(4) {
        0 => Content::None,
        1 if parts.font_size.is_some() => Content::Text(rng.pick(&TEXTS)),
        2 => Content::Image(rng.below(IMAGE_SIZES.len())),
        _ => Content::Measured(rng.pick(&[Vec2::new(30., 12.), Vec2::new(7.5, 150.)])),
    }
}
