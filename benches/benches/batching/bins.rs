//! Entities that enter and leave the bins of a phase, as they do when they spawn, become visible,
//! get another mesh or despawn.

use crate::{
    config,
    scene::{entity_count, Sharing},
};
use benches::bench;
use bevy_asset::Assets;
use bevy_core_pipeline::core_3d::{Opaque3d, Opaque3dBatchSetKey, Opaque3dBinKey};
use bevy_ecs::entity::Entity;
use bevy_mesh::Mesh;
use bevy_render::{
    batching::gpu_preprocessing::GpuPreprocessingMode,
    mesh::allocator::MeshSlabs,
    render_phase::{
        BinnedRenderPhase, BinnedRenderPhaseType, DrawFunctionId, InputUniformIndex,
        ViewBinnedRenderPhases,
    },
    render_resource::CachedRenderPipelineId,
    sync_world::MainEntity,
    view::RetainedViewEntity,
};
use chacha20::ChaCha8Rng;
use core::{hint::black_box, time::Duration};
use criterion::{criterion_group, BenchmarkId, Criterion, Throughput};
use rand::{seq::SliceRandom, SeedableRng};
use std::time::Instant;

criterion_group!(name = benches; config = config(); targets = multidrawable, batchable);

const ENTITIES: usize = 10_000;

/// Bins for GPU culling, which keep the buffers for the GPU up to date with each change.
fn multidrawable(c: &mut Criterion) {
    bench_bins(
        c,
        bench!("multidrawable"),
        GpuPreprocessingMode::Culling,
        BinnedRenderPhaseType::MultidrawableMesh,
        &Sharing::ALL,
    );
}

/// Bins for devices without GPU culling and for 2D, which hold only the entities.
fn batchable(c: &mut Criterion) {
    bench_bins(
        c,
        bench!("batchable"),
        GpuPreprocessingMode::PreprocessingOnly,
        BinnedRenderPhaseType::BatchableMesh,
        &[Sharing::Material],
    );
}

fn bench_bins(
    c: &mut Criterion,
    name: &str,
    mode: GpuPreprocessingMode,
    phase_type: BinnedRenderPhaseType,
    sharings: &[Sharing],
) {
    let entities = entity_count(ENTITIES);
    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Elements(entities as u64));
    for &sharing in sharings {
        let items = shuffled_items(entities, sharing);
        let view = RetainedViewEntity::new(Entity::PLACEHOLDER.into(), None, 0);
        let mut phases = ViewBinnedRenderPhases::<Opaque3d>::default();
        phases.prepare_for_new_frame(view, mode);
        let phase = phases.get_mut(&view).expect("the phase was just added");

        fill(phase, &items, phase_type);
        assert_eq!(
            bin_count(phase),
            expected_bin_count(entities, sharing, mode)
        );
        empty(phase, &items);
        assert!(phase.is_empty());

        group.bench_function(BenchmarkId::new("add", sharing.name()), |b| {
            b.iter_custom(|iterations| {
                let mut total = Duration::ZERO;
                for _ in 0..iterations {
                    total += fill(phase, &items, phase_type);
                    empty(phase, &items);
                }
                total
            });
        });
        group.bench_function(BenchmarkId::new("remove", sharing.name()), |b| {
            b.iter_custom(|iterations| {
                let mut total = Duration::ZERO;
                for _ in 0..iterations {
                    fill(phase, &items, phase_type);
                    total += empty(phase, &items);
                }
                total
            });
        });
    }
    group.finish();
}

struct Item {
    batch_set_key: Opaque3dBatchSetKey,
    bin_key: Opaque3dBinKey,
    entity: MainEntity,
    input_index: InputUniformIndex,
}

/// Returns the items in an order that has nothing to do with their entities or bins.
fn shuffled_items(entities: usize, sharing: Sharing) -> Vec<Item> {
    let meshes = Assets::<Mesh>::default();
    let mesh_handles: Vec<_> = (0..sharing.mesh_count(entities))
        .map(|_| meshes.reserve_handle())
        .collect();
    let materials = sharing.material_count(entities);

    let mut items: Vec<Item> = (0..entities)
        .map(|index| Item {
            batch_set_key: batch_set_key(index % materials),
            bin_key: Opaque3dBinKey {
                asset_id: mesh_handles[index % mesh_handles.len()].id().untyped(),
            },
            entity: Entity::from_raw_u32(index as u32)
                .expect("the index is far below the maximum")
                .into(),
            input_index: InputUniformIndex(index as u32),
        })
        .collect();
    items.shuffle(&mut ChaCha8Rng::seed_from_u64(42));
    items
}

fn batch_set_key(material: usize) -> Opaque3dBatchSetKey {
    Opaque3dBatchSetKey {
        pipeline: CachedRenderPipelineId::new(0),
        draw_function: DrawFunctionId(0),
        material_bind_group_index: Some(material as u32),
        slabs: MeshSlabs {
            index_slab_id: Some(Default::default()),
            ..Default::default()
        },
        lightmap_slab: None,
    }
}

fn fill(
    phase: &mut BinnedRenderPhase<Opaque3d>,
    items: &[Item],
    phase_type: BinnedRenderPhaseType,
) -> Duration {
    let start = Instant::now();
    for item in items {
        phase.add(
            item.batch_set_key.clone(),
            item.bin_key.clone(),
            (Entity::PLACEHOLDER, item.entity),
            item.input_index,
            phase_type,
        );
    }
    black_box(phase);
    start.elapsed()
}

fn empty(phase: &mut BinnedRenderPhase<Opaque3d>, items: &[Item]) -> Duration {
    let start = Instant::now();
    for item in items {
        phase.remove(item.entity);
    }
    black_box(phase);
    start.elapsed()
}

/// Counts batch sets for multidrawable meshes, since their bins can't be seen from here.
fn bin_count(phase: &BinnedRenderPhase<Opaque3d>) -> usize {
    phase.multidrawable_meshes.len() + phase.batchable_meshes.len()
}

fn expected_bin_count(entities: usize, sharing: Sharing, mode: GpuPreprocessingMode) -> usize {
    let materials = sharing.material_count(entities);
    if mode == GpuPreprocessingMode::Culling {
        materials
    } else {
        materials.max(sharing.mesh_count(entities))
    }
}
