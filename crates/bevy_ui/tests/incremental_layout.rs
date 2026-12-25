//! UI layout is incremental: it only looks again at what it thinks has changed. These tests
//! check that it thinks right, by laying out the same tree twice.
//!
//! A run starts from a seed and an empty tree, and makes random edits: nodes are spawned,
//! moved, restyled, scrolled, clipped, despawned and so on. Each edit goes to a world that
//! lives through the whole run, followed by one update. Then a second world is built from
//! the tree as it is by then, and both must agree on the `ComputedNode`,
//! `UiGlobalTransform` and `CalculatedClip` of every UI node.
//!
//! Each update follows exactly one edit, apart from what a node is spawned with. What
//! layout makes of several edits before one update is not compared here, and it is known
//! to differ for some of them. The order in which nodes are drawn, `UiStack`, is not
//! compared either.
//!
//! Where the two are known to differ, the runs stay clear, and a test in
//! `known_differences` shows the difference instead. What the runs found and what was
//! fixed since is in `found`. `upstream_fixes`, `scrolling` and `units` have sequences that
//! the seeds that run by default don't come to make.

#[path = "incremental_layout/mod.rs"]
mod harness;

#[path = "incremental_layout/found.rs"]
mod found;

#[path = "incremental_layout/known_differences.rs"]
mod known_differences;

#[path = "incremental_layout/scrolling.rs"]
mod scrolling;

#[path = "incremental_layout/units.rs"]
mod units;

#[path = "incremental_layout/upstream_fixes.rs"]
mod upstream_fixes;

use core::ops::Range;

use bevy_text::FontSize;

use harness::{
    case::{built, spawn, tree_after},
    random::random_edits,
    run::first_failure,
    shrink::shrink,
    tree::{Content, PartChange, IMAGE_SIZES},
};

/// Edits in one run. Long runs reach states that need a history.
const STEPS: usize = 150;

/// Names one seed, for the tests to run that one alone.
const ONE_SEED: &str = "INCREMENTAL_LAYOUT_SEED";

fn is_wanted(seed: u64) -> bool {
    match std::env::var(ONE_SEED) {
        Ok(wanted) => wanted.parse::<u64>().expect("a seed is a number") == seed,
        Err(_) => true,
    }
}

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
         alone: {ONE_SEED}={seed} cargo test -p bevy_ui --test incremental_layout -- \
         --include-ignored",
        failure.step + 1,
        listed.join("\n"),
    );
}

fn check_seeds(seeds: Range<u64>) {
    seeds.filter(|seed| is_wanted(*seed)).for_each(check_seed);
}

// The seeds are spread over several tests, so that they run on several threads.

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
    check_seeds(12..16);
}

// A wider search than there is time for by default, to run by hand after a change to layout.

#[test]
#[ignore = "takes a minute"]
fn incremental_layout_matches_layout_from_scratch_for_seeds_16_to_111() {
    check_seeds(16..112);
}

#[test]
#[ignore = "takes a minute"]
fn incremental_layout_matches_layout_from_scratch_for_seeds_112_to_207() {
    check_seeds(112..208);
}

#[test]
#[ignore = "takes a minute"]
fn incremental_layout_matches_layout_from_scratch_for_seeds_208_to_303() {
    check_seeds(208..304);
}

#[test]
#[ignore = "takes a minute"]
fn incremental_layout_matches_layout_from_scratch_for_seeds_304_to_399() {
    check_seeds(304..400);
}

/// Text and images take part in the runs, so they have to get a size here, where nothing
/// renders them.
#[test]
fn text_and_images_are_laid_out_without_a_renderer() {
    let text = vec![
        PartChange::FontSize(FontSize::Px(16.)),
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
