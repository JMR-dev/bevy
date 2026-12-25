//! Device tests for acceleration structures: a triangle built, compacted,
//! instanced and traced with ray queries; a top level updated in place;
//! and builds, copies and writes the checks refuse.

use ash::vk;

use super::test_scene::{ray_device, Scene, Tracer, BUILD, HITS};
use super::{
    build_sizes, AccelError, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry,
    Indices, Level, Triangles,
};
use crate::barrier::Access;
use crate::commands::CopyMode;
use crate::descriptor::DescriptorError;
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;
/// The largest scratch alignment of the devices here (NVIDIA's).
const SCRATCH_STEP: u64 = 128;

#[test]
#[ignore = "needs a Vulkan device"]
fn builds_compacts_and_traces_one_triangle() {
    let Some(test) = ray_device("builds_compacts_and_traces_one_triangle") else {
        return;
    };
    let scene = Scene::new(&test);
    let compactable = BUILD | Flags::ALLOW_COMPACTION;
    let bottom = scene.structure(Level::Bottom, compactable, scene.triangle());
    let pool = QueryPool::new(
        &test.device,
        "compacted",
        QueryKind::AccelerationStructureCompactedSize,
        1,
    )
    .unwrap();
    let triangle = [scene.triangle()];
    let scratch = BufferSlice::whole(&scene.scratch);
    scene.run(|recorder| {
        // SAFETY: the vertices were written before submission, and the
        // barrier orders the build before the size query.
        unsafe {
            recorder.reset_queries(&pool, 0, 1).unwrap();
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: &bottom,
                    mode: BuildMode::Build,
                    flags: compactable,
                    geometries: &triangle,
                    scratch,
                    bottom_levels: &[],
                })
                .unwrap();
            recorder
                .memory_barrier(
                    &[Access::AccelerationStructureWrite],
                    &[Access::AccelerationStructureRead],
                )
                .unwrap();
            recorder
                .write_acceleration_structure_properties(&[&bottom], &pool, 0)
                .unwrap();
        }
    });
    // SAFETY: the finished submission reset the query first.
    let compacted = unsafe { pool.results(0, 1) }.unwrap()[0].as_ref().unwrap()[0];
    assert!(compacted > 0 && compacted <= bottom.size());
    let compact =
        AccelerationStructure::new(&scene.allocator, "compact", Level::Bottom, compacted).unwrap();
    scene.place(&compact, 0.0);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let tracer = Tracer::new(&test, &scene, &top);
    let instances = [scene.instance_geometry()];
    scene.run(|recorder| {
        // SAFETY: the bottom level was built by the last submission, which
        // the host waited for; the barriers order the copy, the top
        // level's build and the rays.
        unsafe {
            recorder
                .copy_acceleration_structure(&bottom, &compact, CopyMode::Compact)
                .unwrap();
            recorder
                .memory_barrier(
                    &[Access::AccelerationStructureWrite],
                    &[Access::AccelerationStructureRead],
                )
                .unwrap();
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: &top,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &instances,
                    scratch,
                    bottom_levels: &[&compact],
                })
                .unwrap();
            tracer.trace(recorder, &scene.hits);
        }
    });
    assert_eq!(scene.hits(), HITS);
    drop((tracer, top, compact, bottom, pool, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn updates_a_top_level_in_place() {
    let Some(test) = ray_device("updates_a_top_level_in_place") else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let updatable = BUILD | Flags::ALLOW_UPDATE;
    let top = scene.structure(Level::Top, updatable, scene.instance_geometry());
    let tracer = Tracer::new(&test, &scene, &top);
    let (triangle, instances) = ([scene.triangle()], [scene.instance_geometry()]);
    let scratch = BufferSlice::whole(&scene.scratch);
    scene.place(&bottom, 0.0);
    scene.run(|recorder| {
        // SAFETY: the inputs were written before submission, and the
        // barriers order both builds and the rays.
        unsafe {
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: &bottom,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &triangle,
                    scratch,
                    bottom_levels: &[],
                })
                .unwrap();
            // The top level's build reads the bottom level and reuses the
            // scratch memory; a structure write covers both.
            recorder
                .memory_barrier(
                    &[Access::AccelerationStructureWrite],
                    &[Access::AccelerationStructureWrite],
                )
                .unwrap();
            let build = BuildDesc {
                destination: &top,
                mode: BuildMode::Build,
                flags: updatable,
                geometries: &instances,
                scratch,
                bottom_levels: &[&bottom],
            };
            recorder.build_acceleration_structure(&build).unwrap();
            tracer.trace(recorder, &scene.hits);
        }
    });
    assert_eq!(scene.hits(), HITS);
    // The top level keeps the bottom level it instances.
    let bottom_address = bottom.address();
    drop(bottom);
    let moved = [
        [1.0, 0.0, 0.0, 10.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let flags = vk::GeometryInstanceFlagsKHR::TRIANGLE_FACING_CULL_DISABLE;
    let packed = super::instance(moved, (0, 0xff), (0, flags), bottom_address).unwrap();
    let bytes = super::instance_bytes(&packed);
    scene.instances.map().unwrap().write(0, &bytes).unwrap();
    scene.run(|recorder| {
        // SAFETY: the instance was rewritten after the last submission
        // finished; the barriers order the update and the rays.
        unsafe {
            let update = BuildDesc {
                destination: &top,
                mode: BuildMode::Update { source: &top },
                flags: updatable,
                geometries: &instances,
                scratch,
                bottom_levels: &[],
            };
            recorder.build_acceleration_structure(&update).unwrap();
            tracer.trace(recorder, &scene.hits);
        }
    });
    assert_eq!(scene.hits(), [0; 4]);
    drop((tracer, top, scene));
    test.finish();
}

/// `triangle` with each part an update must keep changed in turn.
fn changed_forms(triangle: Triangles<'_>) -> [Triangles<'_>; 5] {
    let slice = triangle.vertices;
    let index_type = vk::IndexType::UINT32;
    [
        Triangles {
            flags: vk::GeometryFlagsKHR::empty(),
            ..triangle
        },
        Triangles {
            format: vk::Format::R32G32_SFLOAT,
            ..triangle
        },
        Triangles {
            max_vertex: 1,
            ..triangle
        },
        Triangles {
            indices: Some(Indices { slice, index_type }),
            ..triangle
        },
        Triangles {
            transform: Some(slice),
            ..triangle
        },
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn updates_keep_the_form_of_each_geometry() {
    let Some(test) = ray_device("updates_keep_the_form_of_each_geometry") else {
        return;
    };
    let scene = Scene::new(&test);
    let flags = BUILD | Flags::ALLOW_UPDATE;
    let Geometry::Triangles(triangle) = scene.triangle() else {
        unreachable!("the scene's geometry is a triangle");
    };
    let geometries = [Geometry::Triangles(triangle)];
    let built = scene.structure(Level::Bottom, flags, geometries[0]);
    let copy = scene.structure(Level::Bottom, flags, geometries[0]);
    let build = BuildDesc {
        destination: &built,
        mode: BuildMode::Build,
        flags,
        geometries: &geometries,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    };
    let writes = [Access::AccelerationStructureWrite];
    scene.run(|recorder| {
        // SAFETY: the vertices were written before submission, the barrier
        // orders the build before the copy, and each update is refused
        // before recording.
        unsafe {
            recorder.build_acceleration_structure(&build).unwrap();
            recorder.memory_barrier(&writes, &writes).unwrap();
            recorder
                .copy_acceleration_structure(&built, &copy, CopyMode::Clone)
                .unwrap();
            for (index, changed) in changed_forms(triangle).into_iter().enumerate() {
                for source in [&built, &copy] {
                    let result = recorder.build_acceleration_structure(&BuildDesc {
                        mode: BuildMode::Update { source },
                        geometries: &[Geometry::Triangles(changed)],
                        ..build
                    });
                    let expected = "an update keeps each geometry's flags, format, max vertex, \
                                    index type and use of a transform";
                    assert!(
                        matches!(
                            &result,
                            Err(VulkanError::Accel(AccelError::Invalid(why))) if *why == expected
                        ),
                        "change {index}: {result:?}"
                    );
                }
            }
        }
    });
    drop((copy, built, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_builds_copies_and_writes_that_break_the_rules() {
    let Some(test) = ray_device("refuses_builds_copies_and_writes_that_break_the_rules") else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let other = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let triangle = [scene.triangle()];
    let scratch = BufferSlice::whole(&scene.scratch);
    let build = |destination, mode, scratch| BuildDesc {
        destination,
        mode,
        flags: BUILD,
        geometries: &triangle,
        scratch,
        bottom_levels: &[],
    };
    // The scratch buffer's last bytes: one alignment step short of what the
    // build needs, at an offset every device here accepts.
    let needed = build_sizes(&test.device, Level::Bottom, BUILD, &triangle)
        .unwrap()
        .build_scratch;
    let short = (needed - 1) / SCRATCH_STEP * SCRATCH_STEP;
    let tail = BufferSlice {
        buffer: &scene.scratch,
        offset: scene.scratch.size() - short,
    };
    let refused = |result: Result<(), VulkanError>| matches!(result, Err(VulkanError::Accel(_)));
    scene.run(|recorder| {
        // SAFETY: each refused command records nothing; the one build that
        // records has its vertices written before submission.
        unsafe {
            assert!(refused(recorder.build_acceleration_structure(&build(
                &top,
                BuildMode::Build,
                scratch
            ))));
            assert!(matches!(
                recorder.build_acceleration_structure(&build(&bottom, BuildMode::Build, tail)),
                Err(VulkanError::Accel(AccelError::TooSmall { .. }))
            ));
            assert!(refused(recorder.build_acceleration_structure(&build(
                &bottom,
                BuildMode::Update { source: &bottom },
                scratch,
            ))));
            recorder
                .build_acceleration_structure(&build(&bottom, BuildMode::Build, scratch))
                .unwrap();
            assert!(matches!(
                recorder.build_acceleration_structure(&build(
                    &bottom,
                    BuildMode::Update { source: &bottom },
                    scratch,
                )),
                Err(VulkanError::Accel(AccelError::Invalid(_)))
            ));
            assert!(refused(recorder.copy_acceleration_structure(
                &bottom,
                &other,
                CopyMode::Compact
            )));
            assert!(refused(recorder.copy_acceleration_structure(
                &bottom,
                &top,
                CopyMode::Clone
            )));
            for mode in [CopyMode::Clone, CopyMode::Compact] {
                assert!(matches!(
                    recorder.copy_acceleration_structure(&bottom, &bottom, mode),
                    Err(VulkanError::Accel(AccelError::Invalid(
                        "a copy's source and destination differ"
                    )))
                ));
            }
        }
    });
    let tracer_layout_refuses = Tracer::try_new(&test, &scene, &bottom);
    assert!(matches!(
        tracer_layout_refuses,
        Err(VulkanError::Descriptor(DescriptorError::Invalid(_)))
    ));
    drop((top, bottom, other, scene));
    test.finish();
}
