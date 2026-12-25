//! UI layout is incremental: it only looks again at what it thinks has changed. These tests
//! check that it thinks right, by laying out the same tree twice.
//!
//! A run starts from a seed and an empty tree, and makes random edits: nodes are spawned,
//! moved, restyled, scrolled, clipped, despawned and so on. Each edit goes to a world that
//! lives through the whole run, followed by one update. Then a second world is built from
//! the tree as it is by then, and both must agree on the `ComputedNode`,
//! `UiGlobalTransform` and `CalculatedClip` of every UI node.
//!
//! The order in which nodes are drawn, `UiStack`, is not compared.
//!
//! Where the two are known to differ, the runs stay clear, and a test in
//! `known_differences` shows the difference instead. What the runs found and what was
//! fixed since is in `found`. `upstream_fixes` and `scrolling` have sequences that the
//! seeds that run by default don't come to make.

#[path = "incremental_layout/mod.rs"]
mod harness;

#[path = "incremental_layout/found.rs"]
mod found;

#[path = "incremental_layout/known_differences.rs"]
mod known_differences;

#[path = "incremental_layout/scrolling.rs"]
mod scrolling;

#[path = "incremental_layout/upstream_fixes.rs"]
mod upstream_fixes;

use core::ops::Range;

use harness::{
    case::{built, spawn, tree_after},
    random::random_edits,
    run::first_failure,
    shrink::shrink,
    tree::{Content, Edit, PartChange, IMAGE_SIZES},
};

/// Edits in one run. Long runs reach states that need a history.
const STEPS: usize = 150;

/// The seeds that run by default, a few to each test so that they run on several threads.
const SEEDS: Range<u64> = 0..16;

/// Names one seed for the test of more seeds to run alone.
const ONE_SEED: &str = "INCREMENTAL_LAYOUT_SEED";

fn check_seed(seed: u64) {
    let edits = random_edits(seed, STEPS);
    let Some(failure) = first_failure(&edits) else {
        return;
    };
    let shortest = shrink(edits[..=failure.step].to_vec());
    let report = first_failure(&shortest).map_or(failure.report, |failure| failure.report);
    let listed: Vec<String> = shortest
        .iter()
        .map(|edit| format!("    {edit:?},"))
        .collect();
    panic!(
        "Seed {seed} fails after edit {} of {STEPS}. The fewest of its edits found that still \
         fail, where the last one makes the difference:\n{}\n\n{report}\n\nTo repeat this run \
         alone: {ONE_SEED}={seed} cargo test -p bevy_ui --test incremental_layout -- --ignored",
        failure.step + 1,
        listed.join("\n"),
    );
}

fn check_seeds(seeds: Range<u64>) {
    seeds.for_each(check_seed);
}

#[test]
fn incremental_layout_matches_layout_from_scratch_for_seeds_0_to_3() {
    check_seeds(0..4);
}

#[test]
fn incremental_layout_matches_layout_from_scratch_for_seeds_4_to_7() {
    check_seeds(4..8);
}

#[test]
fn incremental_layout_matches_layout_from_scratch_for_seeds_8_to_11() {
    check_seeds(8..12);
}

#[test]
fn incremental_layout_matches_layout_from_scratch_for_seeds_12_to_15() {
    check_seeds(12..SEEDS.end);
}

/// A wider search than there is time for by default, to run by hand after a change to
/// layout. With a seed in the environment it runs that one instead, whichever it is.
#[test]
#[ignore = "takes minutes"]
fn incremental_layout_matches_layout_from_scratch_for_more_seeds() {
    match std::env::var(ONE_SEED) {
        Ok(seed) => check_seed(seed.parse().expect("a seed is a number")),
        Err(_) => check_seeds(SEEDS.end..400),
    }
}

/// What must come up in the seeds that run by default, as it shows in an edit's `Debug`.
const KINDS_OF_EDITS: [&str; 38] = [
    "Despawn(",
    "Move { ",
    "parent: None",
    "Style(Length(Width",
    "Style(Length(Height",
    "Style(Edges(Margin",
    "Style(Edges(Padding",
    "Style(Edges(Border",
    "Style(BorderRadius(",
    "Style(Display(None)",
    "Style(Display(Flex)",
    "Style(Display(Grid)",
    "Style(Overflow(",
    "Style(ClipMargin(",
    "Style(Position(Absolute)",
    "RemoveNode",
    "InsertNode(",
    "Ghost(true)",
    "Ghost(false)",
    "Fixed(true)",
    "Fixed(false)",
    "OverrideClip(true)",
    "OverrideClip(false)",
    "SecondCamera(true)",
    "Outline(Some(",
    "Outline(None)",
    "Rounding(Some(",
    "Rounding(None)",
    "IgnoreScroll(Some(",
    "IgnoreScroll(None)",
    "Scroll(",
    "Transform(",
    "FontSize(",
    "Content(Text(",
    "Content(Image(",
    "Target { ",
    "UiScale(",
    "RemSize(",
];

/// The runs are only worth as much as their edits. What a node is spawned with doesn't
/// count here: each kind has to come as a change to a node that was laid out before.
#[test]
fn the_seeds_make_every_kind_of_edit() {
    let edits: Vec<Edit> = SEEDS.flat_map(|seed| random_edits(seed, STEPS)).collect();
    let spawns = edits
        .iter()
        .filter(|edit| matches!(edit, Edit::Spawn { .. }));
    assert!(spawns.count() > SEEDS.count());

    let changes: Vec<String> = edits
        .iter()
        .filter(|edit| !matches!(edit, Edit::Spawn { .. }))
        .map(|edit| format!("{edit:?}"))
        .collect();
    for kind in KINDS_OF_EDITS {
        assert!(
            changes.iter().any(|change| change.contains(kind)),
            "no seed makes an edit with `{kind}`"
        );
    }
}

/// Text and images take part in the runs, so they have to get a size here, where nothing
/// renders them.
#[test]
fn text_and_images_are_laid_out_without_a_renderer() {
    let text = vec![
        PartChange::FontSize(16.),
        PartChange::Content(Content::Text("two words")),
    ];
    let image = vec![PartChange::Content(Content::Image(1))];
    let tree = tree_after(&[spawn(0, None, text), spawn(1, None, image)]);

    let outcomes = built(&tree).outcomes(&tree);
    let sizes: Vec<_> = outcomes
        .iter()
        .flatten()
        .map(|outcome| outcome.node.size)
        .collect();

    assert!(sizes[0].x > 16. && sizes[0].y >= 16., "{}", sizes[0]);
    assert_eq!(sizes[1], IMAGE_SIZES[1].as_vec2());
}
