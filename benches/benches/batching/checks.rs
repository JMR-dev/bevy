//! Checks that the batching systems did their work.
//!
//! The renderer has batched each scene before, so what the systems leave behind is there already.
//! That is why [`forget_3d`] and [`forget_2d`] come first: they bring the phases out of order and
//! replace the buffers with new ones. Only what the systems did afterward can then be found.
//!
//! An upload is checked by the buffer that it creates on the GPU, not by the buffer's content.

use crate::scene::{Drawing, Sharing};
use bevy_core_pipeline::{
    core_2d::{Opaque2d, Transparent2d},
    core_3d::{Opaque3d, Transparent3d},
};
use bevy_ecs::prelude::*;
use bevy_pbr::{MeshInputUniform, MeshUniform};
use bevy_render::{
    batching::{
        gpu_preprocessing::{
            BatchedInstanceBuffers, BuildIndirectParametersMetadata, IndirectParametersBuffers,
            IndirectParametersBuildJobs, PhaseBatchedInstanceBuffers,
            PhaseIndirectParametersBuffers, PreprocessWorkItemBuffers, SceneUnpackingBuffers,
            UntypedPhaseBatchedInstanceBuffers,
        },
        no_gpu_preprocessing::BatchedInstanceBuffer,
    },
    render_phase::{
        BinnedPhaseItem, PhaseItem, SortedPhaseItem, ViewBinnedRenderPhases, ViewSortedRenderPhases,
    },
    render_resource::{Buffer, GpuArrayBuffer},
    renderer::RenderDevice,
    view::ExtractedView,
};
use bevy_sprite_render::Mesh2dUniform;
use core::any::TypeId;

type InstanceBuffers3d = BatchedInstanceBuffers<MeshUniform, MeshInputUniform>;

/// Replaces the buffers that the systems for a 3D phase fill.
///
/// The buffers of the other phases stay. The systems visit them in each frame, although they are
/// empty, and that is part of the measured time.
pub fn forget_3d<I: PhaseItem>(render_world: &mut World) {
    let phase = TypeId::of::<I>();
    render_world
        .resource_mut::<InstanceBuffers3d>()
        .phase_instance_buffers
        .remove(&phase);
    render_world.insert_resource(PhaseBatchedInstanceBuffers::<I, MeshUniform>::default());
    render_world
        .resource_mut::<IndirectParametersBuffers>()
        .remove(&phase);
    render_world.insert_resource(BuildIndirectParametersMetadata::default());

    let new_buffers = SceneUnpackingBuffers::default();
    let mut unpacking = render_world.resource_mut::<SceneUnpackingBuffers>();
    unpacking.bin_unpacking_metadata = new_buffers.bin_unpacking_metadata;
    unpacking.uniform_allocation_metadata = new_buffers.uniform_allocation_metadata;
    unpacking
        .view_phase_buffers
        .retain(|key, _| key.phase != phase);

    let parameters = PhaseIndirectParametersBuffers::<I>::from_world(render_world);
    render_world.insert_resource(parameters);
    let build_jobs = IndirectParametersBuildJobs::from_world(render_world);
    render_world.insert_resource(build_jobs);
}

/// Replaces the buffer that the systems for 2D phases fill.
pub fn forget_2d(render_world: &mut World) {
    let limits = render_world.resource::<RenderDevice>().limits();
    render_world.insert_resource(BatchedInstanceBuffer::<Mesh2dUniform>::new(&limits));
}

pub fn reverse_bins<I: BinnedPhaseItem>(render_world: &mut World) {
    for phase in render_world
        .resource_mut::<ViewBinnedRenderPhases<I>>()
        .values_mut()
    {
        phase.multidrawable_meshes.reverse();
        phase.batchable_meshes.reverse();
    }
}

pub fn reverse_items<I: SortedPhaseItem>(render_world: &mut World) {
    for phase in render_world
        .resource_mut::<ViewSortedRenderPhases<I>>()
        .values_mut()
    {
        phase.items.reverse();
    }
}

pub fn check_opaque_3d(render_world: &World, entities: usize, sharing: Sharing, drawing: Drawing) {
    check_bins_are_sorted::<Opaque3d>(render_world);
    check_instances::<Opaque3d>(render_world, entities, drawing);
    if drawing == Drawing::Indirect {
        let batch_sets = sharing.material_count(entities);
        let batches = sharing.batch_count(entities);
        check_indirect_parameters::<Opaque3d>(render_world, batches, batch_sets);
        check_unpacking_jobs(render_world, entities, batches, batch_sets);
    }
}

pub fn check_transparent_3d(render_world: &mut World, entities: usize, sharing: Sharing) {
    check_distances(render_world);
    check_instances::<Transparent3d>(render_world, entities, Drawing::Indirect);

    // Neighbors that share a material but no mesh are drawn together.
    let batches = sharing.batch_count(entities);
    let batch_sets = sharing.material_count(entities);
    check_indirect_parameters::<Transparent3d>(render_world, batches, batch_sets);
}

/// Checks the instance data. The draws that the bins became can't be seen from here.
pub fn check_opaque_2d(render_world: &World, entities: usize) {
    check_bins_are_sorted::<Opaque2d>(render_world);
    check_instances_2d(render_world, entities);
}

pub fn check_transparent_2d(render_world: &World, entities: usize, sharing: Sharing) {
    for phase in render_world
        .resource::<ViewSortedRenderPhases<Transparent2d>>()
        .values()
    {
        assert!(phase.items.values().is_sorted_by_key(|item| item.sort_key));
    }
    check_instances_2d(render_world, entities);
    let draws = sorted_draw_count_2d(render_world);
    assert_eq!(draws, sharing.batch_count(entities));
}

fn check_bins_are_sorted<I: BinnedPhaseItem>(render_world: &World) {
    for phase in render_world
        .resource::<ViewBinnedRenderPhases<I>>()
        .values()
    {
        assert!(phase.multidrawable_meshes.keys().is_sorted());
        assert!(phase.batchable_meshes.keys().is_sorted());
    }
}

/// Checks that the items are ordered by the distance from where their view is now.
fn check_distances(render_world: &mut World) {
    let mut views = render_world.query::<&ExtractedView>();
    let phases = render_world.resource::<ViewSortedRenderPhases<Transparent3d>>();
    let mut checked = 0;
    for view in views.iter(render_world) {
        let Some(phase) = phases.get(&view.retained_view_entity) else {
            continue;
        };
        let rangefinder = view.rangefinder3d();
        let distances = phase
            .items
            .values()
            .map(|item| item.sorting_info.sort_distance(&rangefinder));
        assert!(distances.is_sorted(), "the items weren't sorted");
        checked += 1;
    }
    assert_eq!(checked, 1, "the scene has one camera");
}

/// Checks the instances that a 3D phase draws, and the work items for the preprocessing shader.
fn check_instances<I: PhaseItem>(render_world: &World, entities: usize, drawing: Drawing) {
    let buffers = render_world
        .resource::<InstanceBuffers3d>()
        .phase_instance_buffers
        .get(&TypeId::of::<I>())
        .expect("the buffers of the phase were collected");
    assert_eq!(buffers.data_buffer.len(), entities);
    assert_uploaded("instances", buffers.data_buffer.buffer());
    check_work_items(buffers, entities, drawing);
}

fn check_work_items(
    buffers: &UntypedPhaseBatchedInstanceBuffers<MeshUniform>,
    entities: usize,
    drawing: Drawing,
) {
    assert_eq!(buffers.work_item_buffers.len(), 1, "the scene has one view");
    for work_items in buffers.work_item_buffers.values() {
        let (count, buffer) = match work_items {
            PreprocessWorkItemBuffers::Direct(items) => {
                assert_eq!(drawing, Drawing::Direct);
                (items.len(), items.buffer())
            }
            PreprocessWorkItemBuffers::Indirect { indexed, .. } => {
                assert_eq!(drawing, Drawing::Indirect);
                (indexed.len(), indexed.buffer())
            }
        };
        assert_eq!(count, entities);
        assert_uploaded("work items", buffer);
    }
}

/// Checks the parameters of the indirect draws, and the jobs for the shader that completes them.
fn check_indirect_parameters<I: PhaseItem>(
    render_world: &World,
    batches: usize,
    batch_sets: usize,
) {
    let buffers = render_world
        .resource::<IndirectParametersBuffers>()
        .get(&TypeId::of::<I>())
        .expect("the parameters of the phase were collected");
    assert_eq!(buffers.indexed.batch_count(), batches);
    assert_eq!(buffers.batch_set_count(true), batch_sets);
    assert_uploaded("indirect draws", buffers.indexed.data_buffer());
    assert_uploaded("draw metadata", buffers.indexed.metadata_buffer());
    assert_uploaded("batch sets", buffers.indexed.batch_sets_buffer());

    let batches_in_jobs: u32 = render_world
        .resource::<BuildIndirectParametersMetadata>()
        .values()
        .filter_map(|phases| phases.get(&TypeId::of::<I>()))
        .flat_map(|phase| &phase.indexed)
        .map(|job| job.batch_count)
        .sum();
    assert_eq!(batches_in_jobs as usize, batches);
    let build_jobs = render_world.resource::<IndirectParametersBuildJobs>();
    assert_uploaded("build jobs", build_jobs.buffer());
}

/// Checks the jobs for the shader that unpacks the bins, one for each batch set.
fn check_unpacking_jobs(render_world: &World, entities: usize, bins: usize, batch_sets: usize) {
    let buffers = render_world.resource::<SceneUnpackingBuffers>();
    let jobs: Vec<_> = buffers
        .view_phase_buffers
        .values()
        .flat_map(|phase| &phase.indexed_unpacking_jobs)
        .collect();
    assert_eq!(jobs.len(), batch_sets);
    let instance_count: u32 = jobs.iter().map(|job| job.mesh_instance_count).sum();
    assert_eq!(instance_count as usize, entities);
    let bin_count: u32 = jobs.iter().map(|job| job.bin_count).sum();
    assert_eq!(bin_count as usize, bins);

    assert_eq!(buffers.bin_unpacking_metadata.len(), batch_sets);
    let unpacking = buffers.bin_unpacking_metadata.buffer();
    assert_uploaded("bin unpacking metadata", unpacking);
    let allocation = buffers.uniform_allocation_metadata.buffer();
    assert_uploaded("uniform allocation metadata", allocation);
}

fn check_instances_2d(render_world: &World, entities: usize) {
    let buffer = &render_world
        .resource::<BatchedInstanceBuffer<Mesh2dUniform>>()
        .0;
    let GpuArrayBuffer::Storage(instances) = buffer else {
        panic!("the device supports storage buffers");
    };
    assert_eq!(instances.len(), entities);
    assert_uploaded("2D instances", instances.buffer());
}

/// The number of draws for transparent 2D meshes. The first item of each batch has the range of
/// the whole batch, and rendering skips the others.
fn sorted_draw_count_2d(render_world: &World) -> usize {
    let mut draws = 0;
    for phase in render_world
        .resource::<ViewSortedRenderPhases<Transparent2d>>()
        .values()
    {
        let mut index = 0;
        while let Some((_, item)) = phase.items.get_index(index) {
            assert!(!item.batch_range().is_empty(), "an item wasn't batched");
            index += item.batch_range().len();
            draws += 1;
        }
    }
    draws
}

fn assert_uploaded(name: &str, buffer: Option<&Buffer>) {
    assert!(buffer.is_some(), "the {name} weren't uploaded");
}
