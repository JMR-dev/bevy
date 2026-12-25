//! The systems that sort, batch and upload one render phase, and nothing else.
//!
//! The real renderer fills the phase first. Then these systems run on it again and again, as they
//! do in each frame of a scene in which nothing changes.

use crate::{
    config,
    scene::{self, instance_count_3d, Drawing, Sharing},
};
use benches::bench;
use bevy_app::App;
use bevy_core_pipeline::{
    core_2d::{Opaque2d, Transparent2d},
    core_3d::{Opaque3d, Transparent3d},
};
use bevy_ecs::prelude::*;
use bevy_math::Quat;
use bevy_pbr::MeshPipeline;
use bevy_render::{
    batching::{
        gpu_preprocessing::{self, IndirectParametersBuffers},
        no_gpu_preprocessing::{self, BatchedInstanceBuffer},
        sort_binned_render_phase,
    },
    render_phase::{
        sort_phase_system, BinnedPhaseItem, PhaseItem, ViewBinnedRenderPhases,
        ViewSortedRenderPhases,
    },
    render_resource::GpuArrayBuffer,
    renderer::RenderQueue,
    view::ExtractedView,
    RenderApp,
};
use bevy_sprite_render::{Mesh2dPipeline, Mesh2dUniform};
use bevy_transform::components::{GlobalTransform, Transform};
use core::{any::TypeId, time::Duration};
use criterion::{criterion_group, BenchmarkId, Criterion, Throughput};
use std::{cell::LazyCell, time::Instant};

criterion_group!(
    name = benches;
    config = config();
    targets =
        opaque_3d_indirect,
        opaque_3d_direct,
        transparent_3d,
        opaque_2d,
        transparent_2d,
);

const ENTITIES: usize = 10_000;

/// For systems that treat a different mesh and a different material alike.
const ONE_OR_MANY_BATCHES: [Sharing; 2] = [Sharing::Everything, Sharing::Material];

/// Bins that the GPU unpacks and culls, the default on desktop. The CPU's work should depend on
/// the number of batch sets, apart from copying the bins to the GPU.
fn opaque_3d_indirect(c: &mut Criterion) {
    bench_scenes(
        c,
        bench!("opaque_3d_indirect"),
        &Sharing::ALL,
        |entities, sharing| {
            let app = scene::opaque_3d(entities, sharing, Drawing::Indirect);
            let mut batching = Batching::new(app, binned_3d_schedule::<Opaque3d>());
            batching.run();
            let world = batching.world();
            assert_eq!(instance_count_3d::<Opaque3d>(world), entities);
            let counts = (
                sharing.batch_count(entities),
                sharing.material_count(entities),
            );
            assert_eq!(indirect_counts::<Opaque3d>(world), counts);
            batching
        },
    );
}

/// Bins that the CPU unpacks, for cameras with `NoIndirectDrawing` and for devices without GPU
/// culling. Here the CPU visits each entity.
fn opaque_3d_direct(c: &mut Criterion) {
    bench_scenes(
        c,
        bench!("opaque_3d_direct"),
        &ONE_OR_MANY_BATCHES,
        |entities, sharing| {
            let app = scene::opaque_3d(entities, sharing, Drawing::Direct);
            let mut batching = Batching::new(app, binned_3d_schedule::<Opaque3d>());
            batching.run();
            let world = batching.world();
            assert_eq!(instance_count_3d::<Opaque3d>(world), entities);
            assert_eq!(indirect_counts::<Opaque3d>(world), (0, 0));
            batching
        },
    );
}

/// Transparent meshes, which are sorted by distance and batched only with their neighbors. The
/// camera turns between two directions, so that the order changes each time.
fn transparent_3d(c: &mut Criterion) {
    bench_scenes(
        c,
        bench!("transparent_3d"),
        &ONE_OR_MANY_BATCHES,
        |entities, sharing| {
            let app = scene::transparent_3d(entities, sharing);
            let mut batching = Batching::new(app, sorted_3d_schedule());
            batching.before_each = turn_views;
            batching.run();
            let world = batching.world();
            assert_eq!(instance_count_3d::<Transparent3d>(world), entities);
            let batches = sharing.batch_count(entities);
            assert_eq!(indirect_counts::<Transparent3d>(world).0, batches);
            batching
        },
    );
}

/// Bins of 2D meshes, whose instance data the CPU computes.
fn opaque_2d(c: &mut Criterion) {
    bench_scenes(
        c,
        bench!("opaque_2d"),
        &ONE_OR_MANY_BATCHES,
        |entities, sharing| {
            let app = scene::opaque_2d(entities, sharing);
            let mut batching = Batching::new(app, opaque_2d_schedule());
            batching.run();
            let world = batching.world();
            assert_eq!(instance_count_2d(world), entities);
            assert_eq!(bin_count_2d(world), sharing.batch_count(entities));
            batching
        },
    );
}

/// Sorted 2D meshes, whose instance data the CPU computes.
fn transparent_2d(c: &mut Criterion) {
    bench_scenes(
        c,
        bench!("transparent_2d"),
        &ONE_OR_MANY_BATCHES,
        |entities, sharing| {
            let app = scene::transparent_2d(entities, sharing);
            let mut batching = Batching::new(app, transparent_2d_schedule());
            batching.run();
            let world = batching.world();
            assert_eq!(instance_count_2d(world), entities);
            assert_eq!(sorted_draw_count_2d(world), sharing.batch_count(entities));
            batching
        },
    );
}

/// Measures the schedule that `setup` returns, for each kind of sharing.
fn bench_scenes(
    c: &mut Criterion,
    name: &str,
    sharings: &[Sharing],
    setup: impl Fn(usize, Sharing) -> Batching,
) {
    let entities = scene::entity_count(ENTITIES);
    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Elements(entities as u64));
    for &sharing in sharings {
        // Criterion calls the closure for each sample, and not at all if a filter excludes it.
        let mut batching = LazyCell::new(|| setup(entities, sharing));
        group.bench_function(BenchmarkId::from_parameter(sharing.name()), |b| {
            b.iter_custom(|iterations| (0..iterations).map(|_| batching.run()).sum());
        });
    }
    group.finish();
}

struct Batching {
    app: App,
    schedule: Schedule,
    /// Changes the render world before each run, outside the measured time.
    before_each: fn(&mut World),
}

impl Batching {
    fn new(app: App, schedule: Schedule) -> Self {
        Self {
            app,
            schedule,
            before_each: |_| {},
        }
    }

    fn run(&mut self) -> Duration {
        let world = self.app.sub_app_mut(RenderApp).world_mut();
        (self.before_each)(world);

        let start = Instant::now();
        self.schedule.run(world);
        let elapsed = start.elapsed();

        // `wgpu` keeps the uploads until something is submitted.
        world.resource::<RenderQueue>().submit([]);
        elapsed
    }

    fn world(&self) -> &World {
        self.app.sub_app(RenderApp).world()
    }
}

fn binned_3d_schedule<I: BinnedPhaseItem>() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            start_binned_frame::<I>,
            gpu_preprocessing::clear_batched_gpu_instance_buffers::<MeshPipeline>,
            gpu_preprocessing::clear_indirect_parameters_buffers,
            gpu_preprocessing::clear_scene_unpacking_buffers,
            sort_binned_render_phase::<I>,
            gpu_preprocessing::batch_and_prepare_binned_render_phase::<I, MeshPipeline>,
            gpu_preprocessing::write_binned_instance_buffers::<I, MeshPipeline>,
            gpu_preprocessing::collect_buffers_for_phase::<I, MeshPipeline>,
            upload_3d(),
        )
            .chain(),
    );
    schedule
}

fn sorted_3d_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            start_sorted_frame,
            gpu_preprocessing::clear_batched_gpu_instance_buffers::<MeshPipeline>,
            gpu_preprocessing::clear_indirect_parameters_buffers,
            sort_phase_system::<Transparent3d>,
            gpu_preprocessing::batch_and_prepare_sorted_render_phase::<Transparent3d, MeshPipeline>,
            gpu_preprocessing::collect_buffers_for_phase::<Transparent3d, MeshPipeline>,
            upload_3d(),
        )
            .chain(),
    );
    schedule
}

fn upload_3d() -> impl IntoScheduleConfigs<bevy_ecs::system::ScheduleSystem, ()> {
    (
        gpu_preprocessing::write_batched_instance_buffers::<MeshPipeline>,
        gpu_preprocessing::write_indirect_parameters_buffers,
        gpu_preprocessing::prepare_indirect_parameters_build_jobs,
        gpu_preprocessing::write_indirect_parameters_build_jobs,
    )
        .chain()
}

fn opaque_2d_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            start_binned_frame::<Opaque2d>,
            no_gpu_preprocessing::clear_batched_cpu_instance_buffers::<Mesh2dPipeline>,
            sort_binned_render_phase::<Opaque2d>,
            no_gpu_preprocessing::batch_and_prepare_binned_render_phase::<Opaque2d, Mesh2dPipeline>,
            no_gpu_preprocessing::write_batched_instance_buffer::<Mesh2dPipeline>,
        )
            .chain(),
    );
    schedule
}

fn transparent_2d_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.add_systems(
        (
            no_gpu_preprocessing::clear_batched_cpu_instance_buffers::<Mesh2dPipeline>,
            sort_phase_system::<Transparent2d>,
            no_gpu_preprocessing::batch_and_prepare_sorted_render_phase::<
                Transparent2d,
                Mesh2dPipeline,
            >,
            no_gpu_preprocessing::write_batched_instance_buffer::<Mesh2dPipeline>,
        )
            .chain(),
    );
    schedule
}

/// Forgets the batches of the last frame, as the extraction of cameras does.
fn start_binned_frame<I: BinnedPhaseItem>(mut phases: ResMut<ViewBinnedRenderPhases<I>>) {
    for phase in phases.values_mut() {
        phase.prepare_for_new_frame();
    }
}

fn start_sorted_frame(mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>) {
    let views: Vec<_> = phases.keys().copied().collect();
    for view in views {
        phases.prepare_for_new_frame(view);
    }
}

/// Turns each view by a quarter of a circle, or back.
fn turn_views(world: &mut World) {
    let turned = GlobalTransform::from(Transform::from_rotation(Quat::from_rotation_y(
        core::f32::consts::FRAC_PI_2,
    )));
    let mut views = world.query::<&mut ExtractedView>();
    for mut view in views.iter_mut(world) {
        view.world_from_view = if view.world_from_view == turned {
            GlobalTransform::IDENTITY
        } else {
            turned
        };
    }
}

/// The numbers of draws and of batch sets that the last batching of a phase prepared.
fn indirect_counts<I: PhaseItem>(render_world: &World) -> (usize, usize) {
    render_world
        .resource::<IndirectParametersBuffers>()
        .get(&TypeId::of::<I>())
        .map_or((0, 0), |buffers| {
            (buffers.indexed.batch_count(), buffers.batch_set_count(true))
        })
}

fn instance_count_2d(render_world: &World) -> usize {
    match &render_world
        .resource::<BatchedInstanceBuffer<Mesh2dUniform>>()
        .0
    {
        GpuArrayBuffer::Storage(buffer) => buffer.len(),
        GpuArrayBuffer::Uniform(_) => panic!("the device supports storage buffers"),
    }
}

/// The number of bins of opaque 2D meshes, each of which becomes one draw.
fn bin_count_2d(render_world: &World) -> usize {
    render_world
        .resource::<ViewBinnedRenderPhases<Opaque2d>>()
        .values()
        .map(|phase| phase.batchable_meshes.len())
        .sum()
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
