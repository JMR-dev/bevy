//! Checks that the passes of a camera's schedule that use its color target have an order.
//!
//! A view's color target is two textures and a flag that says which one is
//! current. A post-processing pass flips the flag when its system runs, but
//! the GPU does the work of all passes in the order of the built schedule. So
//! if the scheduler may run two such systems in either order, one can read a
//! texture that the other hasn't written yet, and nothing reports it. The
//! scheduler doesn't see the conflict, since both systems only read the
//! `ViewTarget` component.
//!
//! The pairs that upstream leaves open today are listed here, each with what
//! it means. A new pair fails the test, and so does a listed one that got an order.

extern crate alloc;

use alloc::collections::BTreeSet;

use bevy_core_pipeline::schedule::{Core2d, Core3d};
use bevy_ecs::{
    component::{Component, ComponentId},
    schedule::{IntoScheduleConfigs, Schedule, ScheduleLabel, SystemSet},
    system::{Commands, Query},
    world::World,
};
use bevy_render::view::ViewTarget;
use bevy_render_noop_tests::{RenderTestApp, ScheduleOrder};

/// Two passes without an order between them.
struct OpenPair {
    /// The short names of the two systems, in alphabetical order.
    passes: (&'static str, &'static str),
    /// What can happen, or why nothing can.
    meaning: &'static str,
}

/// A system that can read the view target only because it takes the whole world.
struct WorldReader {
    /// The system's short name.
    name: &'static str,
    /// What it draws to instead.
    draws_to: &'static str,
}

const BLUR_AFTER_ANTI_ALIASING: &str = "Both run after tonemapping, in the same set, and name \
    nothing else. If a camera has both, the backdrop blur of UI nodes and this pass can each \
    read the image before the other has written it.";

/// Open in the schedules of 2D and of 3D cameras.
const OPEN_IN_2D_AND_3D: &[OpenPair] = &[
    OpenPair {
        passes: ("blur_regions_pass<32>", "cas"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("blur_regions_pass<32>", "fxaa"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("blur_regions_pass<32>", "smaa"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("fxaa", "smaa"),
        meaning: "Both only say that they run after tonemapping. A camera with both kinds of \
            anti-aliasing is unusual, but nothing forbids it.",
    },
];

/// Open in the schedule of 3D cameras only.
const OPEN_IN_3D: &[OpenPair] = &[OpenPair {
    passes: ("copy_deferred_lighting_id", "msaa_writeback"),
    meaning: "Harmless. The first asks for the view target only so that it runs for views \
        that have one. It copies from the deferred prepass to a depth texture of its own.",
}];

/// Open in the schedule of 3D cameras wherever the atmosphere plugin loads.
/// On the noop backend it never does (see `DeviceProfile`), so this test
/// can't see the pair. It is listed to be known, and counts as known only
/// in a schedule that has both passes.
const OPEN_WITH_THE_ATMOSPHERE: &[OpenPair] = &[OpenPair {
    passes: ("main_transmissive_pass_3d", "render_sky"),
    meaning: "Both run between the opaque and the transparent pass. A transmissive mesh \
        shows a copy of what was drawn before it, so whether the sky is in that copy depends \
        on which of the two the scheduler runs first.",
}];

/// The systems of the 3D schedule that draw mesh phases, for which they take the world.
const WORLD_READERS_IN_3D: &[WorldReader] = &[
    WorldReader {
        name: "early_deferred_prepass",
        draws_to: "the deferred prepass textures",
    },
    WorldReader {
        name: "early_prepass",
        draws_to: "the prepass textures",
    },
    WorldReader {
        name: "late_deferred_prepass",
        draws_to: "the deferred prepass textures",
    },
    WorldReader {
        name: "late_prepass",
        draws_to: "the prepass textures",
    },
    WorldReader {
        name: "per_view_shadow_pass<false>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "per_view_shadow_pass<true>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "shared_shadow_pass<false>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "shared_shadow_pass<true>",
        draws_to: "a shadow map",
    },
];

/// Compares the order of a camera schedule with what is known about it, and
/// returns a line for everything that differs.
///
/// A pair of `pairs_of_absent_passes` is known only if the schedule has both
/// of its passes.
fn complaints(
    label: impl ScheduleLabel,
    known_pairs: &[&OpenPair],
    pairs_of_absent_passes: &[OpenPair],
    known_world_readers: &[WorldReader],
) -> Vec<String> {
    let mut app = RenderTestApp::new();
    // The startup schedule creates what the passes ask for when the schedule is built.
    app.frame();
    let world = app.render_world_mut();
    let order = ScheduleOrder::of(world, label);
    let target = world
        .component_id::<ViewTarget>()
        .expect("a pass that was just built reads the view target");
    let has_pass = |name: &str| order.readers(target).any(|pass| pass.short_name == name);
    let present = pairs_of_absent_passes
        .iter()
        .filter(|pair| has_pass(pair.passes.0) && has_pass(pair.passes.1));
    let known_pairs: Vec<&OpenPair> = known_pairs.iter().copied().chain(present).collect();

    let mut complaints = passes_that_may_lose_their_place(&order, target);
    complaints.extend(world_reader_changes(&order, target, known_world_readers));
    complaints.extend(open_pair_changes(&order, target, &known_pairs));
    complaints
}

/// The readers whose place between the schedule's sets isn't sure, or whose
/// short name another reader has too.
fn passes_that_may_lose_their_place(order: &ScheduleOrder, target: ComponentId) -> Vec<String> {
    let mut complaints = Vec::new();
    let mut names = BTreeSet::new();
    for pass in order.readers(target) {
        if !pass.has_deferred {
            // Only a deferred buffer makes the scheduler keep the order of the
            // schedule's sets for a system that conflicts with nothing.
            complaints.push(format!(
                "`{}` reads the view target without a deferred buffer, so the order of the \
                schedule's sets may not hold for it",
                pass.name
            ));
        }
        if !names.insert(&pass.short_name) {
            complaints.push(format!("two passes are called `{}`", pass.short_name));
        }
    }
    complaints
}

fn world_reader_changes(
    order: &ScheduleOrder,
    target: ComponentId,
    known: &[WorldReader],
) -> Vec<String> {
    let found: BTreeSet<&str> = order
        .readers(target)
        .filter(|pass| !pass.reads_by_name(target))
        .map(|pass| pass.short_name.as_str())
        .collect();
    let is_known = |name: &str| known.iter().any(|reader| reader.name == name);
    let new = found.iter().filter(|name| !is_known(name)).map(|name| {
        format!(
            "`{name}` takes the whole world. If it leaves the view target alone, add it to \
            the list of such systems; if not, order it against the passes"
        )
    });
    let stale = known
        .iter()
        .filter(|reader| !found.contains(reader.name))
        .map(|reader| {
            format!(
                "`{}` (draws to {}) is listed as taking the whole world, which is no longer so",
                reader.name, reader.draws_to
            )
        });
    new.chain(stale).collect()
}

fn open_pair_changes(
    order: &ScheduleOrder,
    target: ComponentId,
    known: &[&OpenPair],
) -> Vec<String> {
    let found: BTreeSet<(&str, &str)> = order
        .unordered_readers(target)
        .into_iter()
        .filter(|(first, second)| first.reads_by_name(target) && second.reads_by_name(target))
        .map(|(first, second)| {
            let (first, second) = (first.short_name.as_str(), second.short_name.as_str());
            (first.min(second), first.max(second))
        })
        .collect();
    let is_known = |pair: &(&str, &str)| known.iter().any(|known| known.passes == *pair);
    let new = found
        .iter()
        .filter(|pair| !is_known(pair))
        .map(|(first, second)| {
            format!(
                "`{first}` and `{second}` both use the view target and have no order. Give them \
            one, or list the pair with what it means"
            )
        });
    let stale = known
        .iter()
        .filter(|pair| !found.contains(&pair.passes))
        .map(|pair| {
            let (first, second) = pair.passes;
            format!(
                "`{first}` and `{second}` are listed as open ({}), which is no longer so",
                pair.meaning
            )
        });
    new.chain(stale).collect()
}

#[test]
fn passes_of_a_3d_camera_that_use_its_target_have_an_order() {
    let known: Vec<&OpenPair> = OPEN_IN_2D_AND_3D.iter().chain(OPEN_IN_3D).collect();

    let complaints = complaints(Core3d, &known, OPEN_WITH_THE_ATMOSPHERE, WORLD_READERS_IN_3D);

    assert!(complaints.is_empty(), "\n{}\n", complaints.join("\n"));
}

#[test]
fn passes_of_a_2d_camera_that_use_its_target_have_an_order() {
    let known: Vec<&OpenPair> = OPEN_IN_2D_AND_3D.iter().collect();

    let complaints = complaints(Core2d, &known, &[], &[]);

    assert!(complaints.is_empty(), "\n{}\n", complaints.join("\n"));
}

#[derive(Component)]
struct Canvas;

#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct Paint;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum Layer {
    Under,
    Over,
}

fn painter<const N: usize>(_: Query<&Canvas>, _: Commands) {}

fn bystander(_: Commands) {}

fn reads_everything(_: &World) {}

/// The short names of the pairs of `Canvas` readers that have no order.
fn open_pairs(schedule: Schedule) -> Vec<(String, String)> {
    let mut world = World::new();
    world.add_schedule(schedule);
    let order = ScheduleOrder::of(&mut world, Paint);
    let canvas = world.component_id::<Canvas>().expect("a painter reads it");
    order
        .unordered_readers(canvas)
        .into_iter()
        .map(|(first, second)| (first.short_name.clone(), second.short_name.clone()))
        .collect()
}

fn pair(first: &str, second: &str) -> (String, String) {
    (first.to_owned(), second.to_owned())
}

#[test]
fn readers_without_an_order_between_them_are_found() {
    let mut schedule = Schedule::new(Paint);
    let ordered = (painter::<1>, painter::<2>).chain();
    schedule.add_systems((ordered, painter::<3>, bystander));

    let open = open_pairs(schedule);

    let expected = [
        pair("painter<1>", "painter<3>"),
        pair("painter<2>", "painter<3>"),
    ];
    assert_eq!(open, expected);
}

#[test]
fn an_order_between_sets_orders_their_readers() {
    let mut schedule = Schedule::new(Paint);
    schedule.configure_sets((Layer::Under, Layer::Over).chain_weak());
    schedule.add_systems((
        painter::<1>.in_set(Layer::Under),
        painter::<2>.in_set(Layer::Over),
        painter::<3>.in_set(Layer::Over),
    ));

    let open = open_pairs(schedule);

    assert_eq!(open, [pair("painter<2>", "painter<3>")]);
}

#[test]
fn a_system_that_takes_the_world_reads_a_component_but_not_by_name() {
    let mut world = World::new();
    let mut schedule = Schedule::new(Paint);
    schedule.add_systems((painter::<1>, reads_everything));
    world.add_schedule(schedule);

    let order = ScheduleOrder::of(&mut world, Paint);

    let canvas = world.component_id::<Canvas>().expect("a painter reads it");
    let by_name: Vec<(&str, bool)> = order
        .readers(canvas)
        .map(|reader| (reader.short_name.as_str(), reader.reads_by_name(canvas)))
        .collect();
    assert_eq!(by_name, [("painter<1>", true), ("reads_everything", false)]);
}
