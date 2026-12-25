//! Tests of the commands and the system parameter that go through an entity's parents.

use super::{CYCLE, SAMPLE};
use crate::{
    commands::BuildChildrenTransformExt,
    components::{GlobalTransform, Transform},
    helper::{ComputeGlobalTransformError, TransformHelper},
    systems::propagate_transforms_for,
};
use alloc::{format, string::ToString};
use bevy_ecs::{
    entity::EntityNotSpawnedError, prelude::*, relationship::RelationshipHookMode,
    system::SystemState,
};
use bevy_math::Vec3;

const PARENT: Transform = Transform {
    translation: Vec3::new(-4.0, 2.0, 1.0),
    rotation: CYCLE,
    scale: Vec3::splat(2.0),
};

/// An entity whose [`GlobalTransform`] is up to date, although no system runs.
fn spawn_global(world: &mut World, transform: Transform) -> Entity {
    world
        .spawn((transform, GlobalTransform::from(transform)))
        .id()
}

/// Checks that the parent's transform and the child's make up the child's old place.
#[track_caller]
fn assert_in_place(world: &World, parent: Transform, child: Entity) {
    let local = *world.get::<Transform>(child).unwrap();
    let actual = GlobalTransform::from(parent).mul_transform(local).affine();
    let expected = SAMPLE.compute_affine();
    assert!(
        actual.abs_diff_eq(expected, 1e-4),
        "{actual} is not {expected}"
    );
}

#[test]
fn a_new_parent_leaves_the_child_in_place() {
    let mut world = World::new();
    let parent = spawn_global(&mut world, PARENT);
    let child = spawn_global(&mut world, SAMPLE);
    world.entity_mut(child).set_parent_in_place(parent);
    assert_eq!(world.get::<ChildOf>(child), Some(&ChildOf(parent)));
    assert_in_place(&world, PARENT, child);

    world.entity_mut(child).remove_parent_in_place();
    assert_eq!(world.get::<ChildOf>(child), None);
    assert_in_place(&world, Transform::IDENTITY, child);
}

#[test]
fn commands_leave_the_child_in_place() {
    let mut world = World::new();
    let parent = spawn_global(&mut world, PARENT);
    let child = spawn_global(&mut world, SAMPLE);
    world.commands().entity(child).set_parent_in_place(parent);
    assert_eq!(*world.get::<Transform>(child).unwrap(), SAMPLE);
    world.flush();
    assert_eq!(world.get::<ChildOf>(child), Some(&ChildOf(parent)));
    assert_in_place(&world, PARENT, child);

    world.commands().entity(child).remove_parent_in_place();
    world.flush();
    assert_eq!(world.get::<ChildOf>(child), None);
    assert_in_place(&world, Transform::IDENTITY, child);
}

#[test]
fn a_missing_parent_or_transform_changes_no_transform() {
    let mut world = World::new();
    let child = spawn_global(&mut world, SAMPLE);
    let despawned = world.spawn_empty().id();
    world.despawn(despawned);
    world.entity_mut(child).set_parent_in_place(despawned);
    assert_eq!(world.get::<ChildOf>(child), None);
    assert_eq!(*world.get::<Transform>(child).unwrap(), SAMPLE);

    let bare = world.spawn_empty().id();
    world.entity_mut(child).set_parent_in_place(bare);
    assert_eq!(world.get::<ChildOf>(child), Some(&ChildOf(bare)));
    assert_eq!(*world.get::<Transform>(child).unwrap(), SAMPLE);

    let parent = spawn_global(&mut world, PARENT);
    world.entity_mut(bare).set_parent_in_place(parent);
    assert_eq!(world.get::<ChildOf>(bare), Some(&ChildOf(parent)));
    world.entity_mut(bare).remove_parent_in_place();
    assert_eq!(world.get::<ChildOf>(bare), None);
    assert!(!world.entity(bare).contains::<Transform>());
}

/// What [`TransformHelper`] says about the entity.
fn compute(
    world: &mut World,
    entity: Entity,
) -> Result<GlobalTransform, ComputeGlobalTransformError> {
    let mut state = SystemState::<TransformHelper>::new(world);
    let helper = state.get(world).unwrap();
    helper.compute_global_transform(entity)
}

#[test]
fn the_helper_names_what_is_missing() {
    use ComputeGlobalTransformError::*;
    let mut world = World::new();
    let bare = world.spawn_empty().id();
    let child_of_bare = world.spawn((SAMPLE, ChildOf(bare))).id();
    let despawned = world.spawn_empty().id();
    world.despawn(despawned);
    let orphan = world.spawn(SAMPLE).id();
    world
        .entity_mut(orphan)
        .insert_with_relationship_hook_mode(ChildOf(despawned), RelationshipHookMode::Skip);

    let error = compute(&mut world, bare).unwrap_err();
    assert!(matches!(error, MissingTransform(entity) if entity == bare));
    let error = compute(&mut world, child_of_bare).unwrap_err();
    assert!(matches!(error, MissingTransform(entity) if entity == bare));
    assert_eq!(
        error.to_string(),
        format!("The entity {bare:?} or one of its ancestors is missing the `Transform` component")
    );

    let is_despawned = |error: EntityNotSpawnedError| error.entity() == despawned;
    let error = compute(&mut world, despawned).unwrap_err();
    assert!(matches!(error, NoSuchEntity(error) if is_despawned(error)));
    let error = compute(&mut world, orphan).unwrap_err();
    assert!(matches!(error, MalformedHierarchy(error) if is_despawned(error)));
}

#[derive(Component)]
struct Marked;

/// Runs the function, and returns what `tracing` logs on this thread.
#[cfg(feature = "trace")]
fn log_of(function: impl FnOnce()) -> alloc::string::String {
    use std::{io, sync::mpsc};
    use tracing_subscriber::util::SubscriberInitExt;

    struct Writer(mpsc::Sender<alloc::vec::Vec<u8>>);
    impl io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.send(bytes.into()).map_err(io::Error::other)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let (sender, receiver) = mpsc::channel();
    let guard = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || Writer(sender.clone()))
        .set_default();
    function();
    drop(guard);
    let bytes = receiver.try_iter().flatten().collect();
    alloc::string::String::from_utf8(bytes).unwrap()
}

fn compute_marked_twice(world: &mut World) {
    for _ in 0..2 {
        world
            .run_system_cached(propagate_transforms_for::<With<Marked>>)
            .unwrap();
    }
}

/// The process logs the failure only once, so this has to stay the only test that causes it.
#[test]
fn matching_entities_are_computed_at_once() {
    let mut world = World::new();
    let parent = world.spawn(PARENT).id();
    let marked = world.spawn((SAMPLE, ChildOf(parent), Marked)).id();
    let unmarked = world.spawn((SAMPLE, ChildOf(parent))).id();
    let bare = world.spawn_empty().id();
    let failing = world.spawn((SAMPLE, ChildOf(bare), Marked)).id();

    #[cfg(not(feature = "trace"))]
    compute_marked_twice(&mut world);
    #[cfg(feature = "trace")]
    {
        let log = log_of(|| compute_marked_twice(&mut world));
        let warning = format!("Failed to compute GlobalTransform for entity {failing:?}");
        assert_eq!(log.matches(&warning).count(), 1, "{log}");
    }

    let global = |entity| world.get::<GlobalTransform>(entity).unwrap().affine();
    let expected = PARENT.compute_affine() * SAMPLE.compute_affine();
    assert!(global(marked).abs_diff_eq(expected, 1e-4));
    let untouched = GlobalTransform::IDENTITY.affine();
    assert_eq!(global(failing), untouched);
    assert_eq!(global(unmarked), untouched);
}
