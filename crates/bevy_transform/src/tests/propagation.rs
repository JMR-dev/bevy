//! Tests of the systems that keep [`GlobalTransform`] up to date.

use super::{CYCLE, QUARTER_TURN, SAMPLE};
#[cfg(feature = "std")]
use crate::systems::PropagateTransformsParams;
use crate::{
    components::{GlobalTransform, Transform},
    systems::{propagate_transforms, sync_simple_transforms, StaticTransformOptimizations},
};
use alloc::{vec, vec::Vec};
use bevy_ecs::{prelude::*, relationship::RelationshipHookMode};
use bevy_math::{Affine3A, Quat, Vec3};
use bevy_tasks::{ComputeTaskPool, TaskPool};
use StaticTransformOptimizations::{Disabled, Enabled};

/// `bevy_tasks` shares the state between threads if its own `multi_threaded` is on, whatever the
/// features of this crate are. The test fails to compile if that isn't possible.
#[cfg(feature = "std")]
#[test]
fn threads_can_share_the_state() {
    fn is_shareable<T: Sync>() {}
    is_shareable::<PropagateTransformsParams<'static, 'static>>();
}

fn world_with(optimizations: StaticTransformOptimizations) -> World {
    ComputeTaskPool::get_or_init(TaskPool::default);
    let mut world = World::new();
    world.insert_resource(optimizations);
    world
}

fn propagate(world: &mut World) {
    world.run_system_cached(propagate_transforms).unwrap();
    world.run_system_cached(sync_simple_transforms).unwrap();
}

fn affine(world: &World, entity: Entity) -> Affine3A {
    world.get::<GlobalTransform>(entity).unwrap().affine()
}

/// The product of the transforms from the root to the entity, one after the other.
fn expected_affine(world: &World, entity: Entity) -> Affine3A {
    let mut path = vec![entity];
    while let Some(parent) = world.get::<ChildOf>(path[path.len() - 1]) {
        path.push(parent.parent());
    }
    let local = |entity| world.get::<Transform>(entity).unwrap().compute_affine();
    let root = path.pop().unwrap();
    path.into_iter()
        .rev()
        .fold(local(root), |global, entity| global * local(entity))
}

/// Numbers that look random, but are the same in each run. This is Marsaglia's xorshift64.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    fn transform(&mut self) -> Transform {
        let mut coordinate = || self.below(19) as f32 - 9.0;
        let translation = Vec3::new(coordinate(), coordinate(), coordinate());
        Transform {
            translation,
            rotation: [Quat::IDENTITY, QUARTER_TURN, CYCLE][self.below(3)],
            scale: [Vec3::ONE, Vec3::new(1.5, 1.0, 0.5)][self.below(2)],
        }
    }
}

/// Tasks are handed to the threads 256 at a time, so this makes work for several. Miri is slow, but
/// also gets more than one portion.
const ENTITIES: usize = if cfg!(miri) { 600 } else { 4_000 };

/// Changes about an eighth of all transforms, and a few places in the hierarchy. A parent always
/// comes before its children in the list, so there are no cycles.
fn change_some(world: &mut World, entities: &[Entity], numbers: &mut Numbers) {
    for _ in 0..ENTITIES / 8 {
        let entity = entities[numbers.below(ENTITIES)];
        *world.get_mut::<Transform>(entity).unwrap() = numbers.transform();
    }
    for _ in 0..ENTITIES / 40 {
        let index = 1 + numbers.below(ENTITIES - 1);
        let parent = entities[numbers.below(index)];
        world.entity_mut(entities[index]).insert(ChildOf(parent));
        let orphan = entities[numbers.below(ENTITIES)];
        world.entity_mut(orphan).remove::<ChildOf>();
    }
}

/// Compares the systems, which run on several threads with the feature `multi_threaded`, with a
/// loop over each entity's parents. Both multiply in the same order, so there is no rounding error
/// between them.
#[test]
fn every_entity_gets_the_product_of_its_parents() {
    for optimizations in [Enabled, Disabled] {
        let mut world = world_with(optimizations);
        let mut numbers = Numbers(0x2545_F491_4F6C_DD1D);
        let mut entities: Vec<Entity> = Vec::with_capacity(ENTITIES);
        for index in 0..ENTITIES {
            let entity = world.spawn(numbers.transform()).id();
            // Every eighth one is a root, and half of the others are close to the one before.
            if index % 8 != 0 {
                let distance = [index, 9.min(index)][numbers.below(2)];
                let parent = entities[index - 1 - numbers.below(distance)];
                world.entity_mut(entity).insert(ChildOf(parent));
            }
            entities.push(entity);
        }
        for round in 0..6 {
            propagate(&mut world);
            for &entity in &entities {
                assert_eq!(
                    affine(&world, entity),
                    expected_affine(&world, entity),
                    "{entity} in round {round}, {optimizations:?}"
                );
            }
            change_some(&mut world, &entities, &mut numbers);
        }
    }
}

/// A root with a child and a grandchild.
fn spawn_family(world: &mut World) -> [Entity; 3] {
    let root = world.spawn(SAMPLE).id();
    let child = world.spawn((SAMPLE, ChildOf(root))).id();
    let grandchild = world.spawn((SAMPLE, ChildOf(child))).id();
    [root, child, grandchild]
}

/// The systems never compare the [`GlobalTransform`] of an entity that didn't change, so a wrong
/// value stays there. That shows whether they went to the entity.
#[test]
fn static_subtrees_are_skipped_if_that_is_enabled() {
    for (optimizations, skipped) in [(Enabled, true), (Disabled, false)] {
        let mut world = world_with(optimizations);
        let [root, child, grandchild] = spawn_family(&mut world);
        propagate(&mut world);
        let wrong = GlobalTransform::from_xyz(1.0, 2.0, 3.0);
        *world.get_mut::<GlobalTransform>(grandchild).unwrap() = wrong;
        // The transform counts as changed, but its value is the same.
        world.get_mut::<Transform>(root).unwrap().set_changed();
        propagate(&mut world);
        assert_eq!(affine(&world, child), expected_affine(&world, child));
        let was_skipped = affine(&world, grandchild) == wrong.affine();
        assert_eq!(was_skipped, skipped, "{optimizations:?}");
    }
}

#[test]
fn a_changed_entity_between_static_ones_is_found() {
    let mut world = world_with(Enabled);
    let [root, child, grandchild] = spawn_family(&mut world);
    propagate(&mut world);
    for changed in [vec![grandchild], vec![child], vec![root, grandchild]] {
        for entity in changed {
            world.get_mut::<Transform>(entity).unwrap().translation.y += 1.0;
        }
        propagate(&mut world);
        for entity in [root, child, grandchild] {
            assert_eq!(affine(&world, entity), expected_affine(&world, entity));
        }
    }
}

#[test]
fn an_orphan_that_also_moved_is_updated() {
    for optimizations in [Enabled, Disabled] {
        let mut world = world_with(optimizations);
        let [root, child, grandchild] = spawn_family(&mut world);
        propagate(&mut world);
        for orphan in [child, grandchild] {
            world.entity_mut(orphan).remove::<ChildOf>();
            world.get_mut::<Transform>(orphan).unwrap().translation.x += 1.0;
        }
        propagate(&mut world);
        for entity in [root, child, grandchild] {
            assert_eq!(affine(&world, entity), expected_affine(&world, entity));
        }
    }
}

/// Such a hierarchy isn't supported, and `bevy_app` warns about it. The entities next to the one
/// without a [`Transform`] still have to be right.
#[test]
fn an_entity_without_a_transform_interrupts_the_hierarchy() {
    let mut world = world_with(Enabled);
    let [root, child, _] = spawn_family(&mut world);
    let bare = world.spawn(ChildOf(root)).id();
    let [below, child_below, grandchild_below] = spawn_family(&mut world);
    world.entity_mut(below).insert(ChildOf(bare));
    propagate(&mut world);
    for change in 0..2 {
        assert_eq!(affine(&world, child), expected_affine(&world, child));
        let local = |entity| world.get::<Transform>(entity).unwrap().compute_affine();
        assert_eq!(affine(&world, below), local(below));
        let expected = local(below) * local(child_below);
        assert_eq!(affine(&world, child_below), expected);
        let expected = expected * local(grandchild_below);
        assert_eq!(affine(&world, grandchild_below), expected, "{change}");

        let mut transform = world.get_mut::<Transform>(grandchild_below).unwrap();
        transform.translation.z += 1.0;
        propagate(&mut world);
    }
}

/// A child in the list of one parent that names another one could be visited by two threads at
/// once, so it has to be noticed.
#[test]
#[should_panic(expected = "Malformed hierarchy")]
fn a_child_that_names_another_parent_is_refused() {
    let mut world = world_with(Enabled);
    let [_, child, _] = spawn_family(&mut world);
    let other = world.spawn(SAMPLE).id();
    world
        .entity_mut(child)
        .insert_with_relationship_hook_mode(ChildOf(other), RelationshipHookMode::Skip);
    propagate(&mut world);
}
