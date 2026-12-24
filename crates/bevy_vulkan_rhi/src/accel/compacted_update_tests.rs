//! Device tests for updating compacted structures: they need only their
//! compacted size, in place or into another structure, and only an update
//! from a compacted source gets by with less than the build size.

use alloc::sync::Arc;

use ash::vk;

use super::test_scene::{ray_device, Scene, Tracer, BUILD, HITS, INPUT};
use super::{
    AccelError, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Level,
    Triangles,
};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandRecorder, CopyMode};
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;

/// Enough triangles that compaction saves space on NVIDIA.
const TRIANGLES: u16 = 2000;
const FLAGS: Flags = Flags::from_raw(
    BUILD.as_raw() | Flags::ALLOW_UPDATE.as_raw() | Flags::ALLOW_COMPACTION.as_raw(),
);

/// The corners of `TRIANGLES` triangles in a row, the first at `first_x`
/// and the rest far from every ray.
fn mesh_bytes(first_x: f32) -> Vec<u8> {
    let far = (1..TRIANGLES).map(|index| 100.0 + 2.0 * f32::from(index));
    core::iter::once(first_x)
        .chain(far)
        .flat_map(|x| [x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x, 1.0, 0.0])
        .flat_map(f32::to_le_bytes)
        .collect()
}

fn mesh_buffer(scene: &Scene, bytes: &[u8]) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "mesh",
        size: bytes.len() as u64,
        usage: INPUT,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
    buffer.map().unwrap().write(0, bytes).unwrap();
    buffer
}

fn mesh(vertices: &Arc<Buffer>) -> Geometry<'_> {
    Geometry::Triangles(Triangles {
        vertices: BufferSlice::whole(vertices),
        format: vk::Format::R32G32B32_SFLOAT,
        stride: 12,
        max_vertex: u32::from(TRIANGLES) * 3 - 1,
        indices: None,
        transform: None,
        count: u32::from(TRIANGLES),
        flags: vk::GeometryFlagsKHR::OPAQUE,
        micromap: None,
    })
}

/// Orders structure writes before later builds, updates and queries; a
/// structure write covers their reads too.
fn order_builds(recorder: &mut CommandRecorder<'_>) {
    recorder
        .memory_barrier(
            &[Access::AccelerationStructureWrite],
            &[Access::AccelerationStructureWrite],
        )
        .unwrap();
}

/// Builds `build` and reads back its compacted size.
fn build_and_size(scene: &Scene, build: &BuildDesc<'_>) -> u64 {
    let kind = QueryKind::AccelerationStructureCompactedSize;
    let queries = QueryPool::new(scene.allocator.device(), "compacted", kind, 1).unwrap();
    scene.run(|recorder| {
        // SAFETY: the vertices were written before submission, and the
        // barrier orders the build before the size query.
        unsafe {
            recorder.reset_queries(&queries, 0, 1).unwrap();
            recorder.build_acceleration_structure(build).unwrap();
            order_builds(recorder);
            recorder
                .write_acceleration_structure_properties(&[build.destination], &queries, 0)
                .unwrap();
        }
    });
    // SAFETY: the finished submission reset the query first.
    unsafe { queries.results(0, 1) }.unwrap()[0]
        .as_ref()
        .unwrap()[0]
}

/// Updates `build`'s source in place, then into `other`, and traces a top
/// level holding `other`.
fn update_twice_and_trace(
    scene: &Scene,
    build: &BuildDesc<'_>,
    other: &Arc<AccelerationStructure>,
    (top, tracer): (&Arc<AccelerationStructure>, &Tracer),
) {
    let instances = [scene.instance_geometry()];
    scene.place(other, 0.0);
    scene.run(|recorder| {
        // SAFETY: the host rewrote the vertices after the last submission
        // finished; the barriers order the updates, the top level's build
        // and the rays.
        unsafe {
            recorder.build_acceleration_structure(build).unwrap();
            order_builds(recorder);
            let onward = BuildDesc {
                destination: other,
                ..*build
            };
            recorder.build_acceleration_structure(&onward).unwrap();
            order_builds(recorder);
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: top,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &instances,
                    scratch: build.scratch,
                    bottom_levels: &[other],
                })
                .unwrap();
            tracer.trace(recorder, &scene.hits);
        }
    });
}

#[test]
#[ignore = "needs a Vulkan device"]
fn updates_a_compacted_structure_of_its_compacted_size() {
    let Some(test) = ray_device("updates_a_compacted_structure_of_its_compacted_size") else {
        return;
    };
    let scene = Scene::new(&test);
    let vertices = mesh_buffer(&scene, &mesh_bytes(50.0));
    let geometry = [mesh(&vertices)];
    let full = scene.structure(Level::Bottom, FLAGS, geometry[0]);
    let build = BuildDesc {
        destination: &full,
        mode: BuildMode::Build,
        flags: FLAGS,
        geometries: &geometry,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    };
    let size = build_and_size(&scene, &build);
    let bottom =
        |name| AccelerationStructure::new(&scene.allocator, name, Level::Bottom, size).unwrap();
    let (compact, other) = (bottom("compact"), bottom("other"));
    scene.run(|recorder| {
        // SAFETY: the source was built by the last submission, which the
        // host waited for.
        unsafe { recorder.copy_acceleration_structure(&full, &compact, CopyMode::Compact) }
            .unwrap();
    });
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let tracer = Tracer::new(&test, &scene, &top);
    // The first triangle moves under the rays, so hits prove the updates.
    vertices.map().unwrap().write(0, &mesh_bytes(0.0)).unwrap();
    let update = BuildDesc {
        destination: &compact,
        mode: BuildMode::Update { source: &compact },
        ..build
    };
    update_twice_and_trace(&scene, &update, &other, (&top, &tracer));
    assert_eq!(scene.hits(), HITS);
    drop((tracer, top, compact, other, full, vertices, scene));
    test.finish();
}

fn assert_too_small(result: Result<(), VulkanError>, size: u64, needed: u64) {
    let expected = AccelError::TooSmall {
        what: "the structure",
        size,
        needed,
    };
    assert!(
        matches!(&result, Err(VulkanError::Accel(error)) if *error == expected),
        "{result:?}"
    );
}

#[test]
#[ignore = "needs a Vulkan device"]
fn other_builds_still_need_the_build_size() {
    let Some(test) = ray_device("other_builds_still_need_the_build_size") else {
        return;
    };
    let scene = Scene::new(&test);
    let vertices = mesh_buffer(&scene, &mesh_bytes(0.0));
    let geometry = [mesh(&vertices)];
    let full = scene.structure(Level::Bottom, FLAGS, geometry[0]);
    let build = BuildDesc {
        destination: &full,
        mode: BuildMode::Build,
        flags: FLAGS,
        geometries: &geometry,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    };
    let short = full.size() - 1;
    let small = AccelerationStructure::new(&scene.allocator, "small", Level::Bottom, short);
    let small = small.unwrap();
    scene.run(|recorder| {
        // SAFETY: the vertices were written before submission, and the
        // other calls are refused before recording.
        unsafe {
            recorder.build_acceleration_structure(&build).unwrap();
            for mode in [BuildMode::Build, BuildMode::Update { source: &full }] {
                let refused = recorder.build_acceleration_structure(&BuildDesc {
                    destination: &small,
                    mode,
                    ..build
                });
                assert_too_small(refused, short, full.size());
            }
        }
    });
    drop((small, full, vertices, scene));
    test.finish();
}
