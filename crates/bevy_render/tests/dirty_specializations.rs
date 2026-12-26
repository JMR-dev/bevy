//! Checks which entities `DirtySpecializations` hands to the systems that
//! specialize pipelines and queue meshes.
//!
//! Six pairs of such systems take their work from these iterators: those of
//! the main pass, the prepass, shadows, 2D meshes, and the wireframes of 3D
//! and of 2D meshes. An entity that an iterator leaves out keeps a stale
//! pipeline or isn't drawn, and one that it yields twice is put into a bin twice.
//!
//! Everything used here is public, so the tests need no access to the crate.

use bevy_ecs::entity::Entity;
use bevy_platform::collections::HashSet;
use bevy_render::{
    camera::DirtySpecializations,
    sync_world::{MainEntity, MainEntityHashSet},
    view::{RenderVisibleEntitiesClass, RetainedViewEntity},
};

const VIEW: u32 = 90;
const OTHER_VIEW: u32 = 91;

fn entity(number: u32) -> Entity {
    Entity::from_raw_u32(number).expect("a small number is a valid id")
}

/// An entity as a view lists it: with an id of its own in the render world.
fn pair(number: u32) -> (Entity, MainEntity) {
    (entity(number + 100), entity(number).into())
}

fn view(number: u32) -> RetainedViewEntity {
    RetainedViewEntity::new(entity(number).into(), None, 0)
}

/// What a view sees in a frame, if it saw `before` in the frame before.
fn seen(before: &[u32], now: &[u32]) -> RenderVisibleEntitiesClass {
    // The renderer sorts the list by main entity, which isn't the order of the numbers.
    let pairs = |numbers: &[u32]| {
        let mut pairs: Vec<_> = numbers.iter().copied().map(pair).collect();
        pairs.sort_unstable_by_key(|&(_, main)| main);
        pairs
    };
    let mut seen = RenderVisibleEntitiesClass::default();
    seen.update_cpu_culled_entities(&pairs(before));
    seen.prepare_for_new_frame();
    seen.update_cpu_culled_entities(&pairs(now));
    seen
}

fn dirty(changed: &[u32], removed: &[u32], views: &[u32]) -> DirtySpecializations {
    let entities = |numbers: &[u32]| numbers.iter().map(|&number| pair(number).1).collect();
    DirtySpecializations {
        changed_renderables: entities(changed),
        removed_renderables: entities(removed),
        views: views.iter().copied().map(view).collect(),
    }
}

/// The numbers of the entities, sorted. One that is yielded twice stays twice.
fn numbers<'a>(entities: impl Iterator<Item = &'a MainEntity>) -> Vec<u32> {
    let mut numbers: Vec<u32> = entities.map(|entity| entity.index_u32()).collect();
    numbers.sort_unstable();
    numbers
}

#[test]
fn a_changed_or_removed_entity_loses_its_pipeline() {
    let dirty = dirty(&[1], &[2], &[]);

    assert_eq!(numbers(dirty.iter_to_despecialize()), [1, 2]);
}

#[test]
fn what_is_new_changed_or_pending_is_specialized() {
    let seen = seen(&[1, 2, 3], &[1, 2, 4]);
    // 9 changed too, but this view doesn't see it.
    let dirty = dirty(&[2, 9], &[], &[OTHER_VIEW]);
    // 1 waited for an asset. So did 3, which has left the view since.
    let pending = HashSet::from_iter([pair(1), pair(3)]);

    let entities = dirty.iter_to_specialize(view(VIEW), &seen, &pending);

    assert_eq!(numbers(entities.map(|(_, main)| main)), [1, 2, 4]);
}

#[test]
fn a_pending_entity_is_found_by_its_main_entity() {
    let seen = seen(&[1], &[1]);
    // The render world gave the entity a new id while it waited.
    let pending = HashSet::from_iter([(entity(555), pair(1).1)]);
    let dirty = dirty(&[], &[], &[]);

    let entities: Vec<_> = dirty
        .iter_to_specialize(view(VIEW), &seen, &pending)
        .collect();

    let (render_entity, main) = pair(1);
    assert_eq!(entities, [(&render_entity, &main)]);
}

#[test]
fn a_changed_view_specializes_all_that_it_sees() {
    let mut seen = seen(&[1, 2, 3], &[1, 2, 4]);
    // An entity that only the GPU culls is in a table of its own.
    let (render_entity, main) = pair(5);
    seen.entities_gpu_culling.insert(main, render_entity);
    let dirty = dirty(&[], &[], &[VIEW]);
    let pending = HashSet::default();

    let entities = dirty.iter_to_specialize(view(VIEW), &seen, &pending);

    assert_eq!(numbers(entities.map(|(_, main)| main)), [1, 2, 4, 5]);
}

/// The entities to dequeue among those that the view has seen, each once.
/// Others don't matter: an entity that is in no bin is dequeued without harm.
fn dequeued(dirty: &DirtySpecializations, seen: &RenderVisibleEntitiesClass) -> Vec<u32> {
    let mut dequeued = numbers(dirty.iter_to_dequeue(view(VIEW), seen));
    dequeued.retain(|number| [1, 2, 3, 4].contains(number));
    dequeued.dedup();
    dequeued
}

#[test]
fn what_left_the_view_or_changed_leaves_its_bin() {
    let seen = seen(&[1, 2, 3], &[1, 2, 4]);

    // 3 left the view, 2 changed, and 1 lost its material and is still seen.
    // 8 and 9 were never seen by this view.
    let entities_changed = dirty(&[2, 9], &[1, 8], &[OTHER_VIEW]);
    assert_eq!(dequeued(&entities_changed, &seen), [1, 2, 3]);

    let view_changed = dirty(&[], &[], &[VIEW]);
    assert_eq!(dequeued(&view_changed, &seen), [1, 2, 3, 4]);
}

#[test]
fn nothing_is_queued_twice() {
    let seen = seen(&[1, 2], &[1, 2, 4]);
    // 4 is new, has changed and waited for an asset: three reasons to queue it.
    let pending = HashSet::from_iter([pair(1), pair(4)]);
    let mut yielded = MainEntityHashSet::default();

    for changed_views in [&[][..], &[VIEW][..]] {
        let dirty = dirty(&[2, 4], &[], changed_views);

        let entities = dirty.iter_to_queue(view(VIEW), &seen, &pending, &mut yielded);

        let queued = numbers(entities.map(|(_, main)| main));
        assert_eq!(
            queued,
            [1, 2, 4],
            "with the changed views {changed_views:?}"
        );
    }
}
