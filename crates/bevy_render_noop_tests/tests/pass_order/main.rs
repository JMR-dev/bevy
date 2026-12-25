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
//! An order isn't enough, though: UI that is drawn after the image went to
//! the camera's target has one. So the order itself is recorded too.
//!
//! `known.rs` has the recorded order and the pairs that upstream leaves open
//! today, each with what it means. A pass that moved fails the test, and so
//! do a new open pair and a listed one that got an order.

extern crate alloc;

mod known;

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
use known::{Known, OpenPair, WorldReader, KNOWN_2D, KNOWN_3D};

/// Compares the order of a camera schedule with what is known about it, and
/// returns a line for everything that differs.
fn complaints(label: impl ScheduleLabel, known: &Known) -> Vec<String> {
    let mut app = RenderTestApp::new();
    // The startup schedule creates what the passes ask for when the schedule is built.
    app.frame();
    let world = app.render_world_mut();
    let order = ScheduleOrder::of(world, label);
    let target = world
        .component_id::<ViewTarget>()
        .expect("a pass that was just built reads the view target");
    let has_pass = |name: &str| order.readers(target).any(|pass| pass.short_name == name);
    let present = known
        .pairs_of_absent_passes
        .iter()
        .filter(|pair| has_pass(pair.passes.0) && has_pass(pair.passes.1));
    let open: Vec<&OpenPair> = known
        .open_pairs
        .iter()
        .copied()
        .flatten()
        .chain(present)
        .collect();

    let mut complaints = passes_that_may_lose_their_place(&order, target);
    complaints.extend(world_reader_changes(&order, target, known.world_readers));
    complaints.extend(open_pair_changes(&order, target, &open));
    complaints.extend(sequence_changes(&order, target, known.sequence, &open));
    complaints
}

/// Compares the order in which the passes run with the recorded one. If
/// anything differs, the last line holds the order as it is now.
fn sequence_changes(
    order: &ScheduleOrder,
    target: ComponentId,
    recorded: &[&str],
    open: &[&OpenPair],
) -> Vec<String> {
    let found: Vec<&str> = order
        .readers_in_order(target)
        .into_iter()
        .filter(|pass| pass.reads_by_name(target))
        .map(|pass| pass.short_name.as_str())
        .collect();
    let new = found
        .iter()
        .filter(|name| !recorded.contains(name))
        .map(|name| format!("`{name}` uses the view target and isn't in the recorded order"));
    let gone = recorded
        .iter()
        .filter(|name| !found.contains(name))
        .map(|name| format!("`{name}` is in the recorded order and is no longer such a pass"));
    let mut changes: Vec<String> = new.chain(gone).collect();
    changes.extend(passes_that_moved(&found, recorded, open));
    if !changes.is_empty() {
        let lines: Vec<String> = found.iter().map(|name| format!("    {name:?},")).collect();
        changes.push(format!(
            "If the order changed on purpose, for example by a merge from upstream, record \
            the new one. This is how the passes run now:\n{}",
            lines.join("\n")
        ));
    }
    changes
}

/// The pairs of passes that run the other way round than recorded. An open
/// pair has no order, so it can't be the wrong way round.
fn passes_that_moved(found: &[&str], recorded: &[&str], open: &[&OpenPair]) -> Vec<String> {
    let place = |name: &str| found.iter().position(|found| *found == name);
    let is_open = |first: &str, second: &str| {
        let pair = (first.min(second), first.max(second));
        open.iter().any(|open| open.passes == pair)
    };
    let mut moved = Vec::new();
    for (index, earlier) in recorded.iter().enumerate() {
        for later in &recorded[index + 1..] {
            let (Some(earlier_place), Some(later_place)) = (place(earlier), place(later)) else {
                continue;
            };
            if earlier_place > later_place && !is_open(earlier, later) {
                moved.push(format!(
                    "`{later}` now runs before `{earlier}`, and is recorded after it"
                ));
            }
        }
    }
    moved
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
fn passes_of_a_3d_camera_that_use_its_target_run_in_the_known_order() {
    let complaints = complaints(Core3d, &KNOWN_3D);

    assert!(complaints.is_empty(), "\n{}\n", complaints.join("\n"));
}

#[test]
fn passes_of_a_2d_camera_that_use_its_target_run_in_the_known_order() {
    let complaints = complaints(Core2d, &KNOWN_2D);

    assert!(complaints.is_empty(), "\n{}\n", complaints.join("\n"));
}

#[test]
fn a_pass_that_runs_before_one_that_it_is_recorded_after_is_named() {
    let recorded = ["draw", "blur", "sharpen", "present"];
    let found = ["draw", "sharpen", "present", "blur"];
    let blur_and_sharpen = OpenPair {
        passes: ("blur", "sharpen"),
        meaning: "",
    };

    let moved = passes_that_moved(&found, &recorded, &[&blur_and_sharpen]);

    assert_eq!(
        moved,
        ["`present` now runs before `blur`, and is recorded after it"]
    );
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
fn readers_come_in_an_order_in_which_they_may_run() {
    let mut world = World::new();
    let mut schedule = Schedule::new(Paint);
    // Added in the opposite order.
    schedule.add_systems((
        painter::<3>.after(painter::<2>),
        painter::<2>.after(painter::<1>),
        painter::<1>,
        bystander,
    ));
    world.add_schedule(schedule);

    let order = ScheduleOrder::of(&mut world, Paint);

    let canvas = world.component_id::<Canvas>().expect("a painter reads it");
    let names: Vec<&str> = order
        .readers_in_order(canvas)
        .into_iter()
        .map(|reader| reader.short_name.as_str())
        .collect();
    assert_eq!(names, ["painter<1>", "painter<2>", "painter<3>"]);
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
