//! Device tests for the sizes, usages and ranges acceleration structure
//! commands refuse, each with the exact error.

use alloc::sync::Arc;

use ash::vk;

use super::test_scene::{ray_device, Scene, BUILD};
use super::{
    accel_limits, build_sizes, AccelError, AccelerationStructure, BufferSlice, BuildDesc,
    BuildMode, BuildSizes, Geometry, Level, SERIAL_ALIGNMENT,
};
use crate::commands::{CommandRecorder, CopyMode};
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};
use crate::test_support::TestDevice;

type Flags = vk::BuildAccelerationStructureFlagsKHR;

/// Asserts `result` is the refusal `expected`.
#[track_caller]
fn assert_refused(result: Result<(), VulkanError>, expected: AccelError) {
    assert!(
        matches!(&result, Err(VulkanError::Accel(error)) if *error == expected),
        "expected {expected:?}, got {result:?}"
    );
}

fn triangle_sizes(test: &TestDevice, scene: &Scene, flags: Flags) -> BuildSizes {
    build_sizes(&test.device, Level::Bottom, flags, &[scene.triangle()]).unwrap()
}

fn bottom_level(scene: &Scene, name: &str, size: u64) -> Arc<AccelerationStructure> {
    AccelerationStructure::new(&scene.allocator, name, Level::Bottom, size).unwrap()
}

/// A build of `geometries` into `destination`, with the scene's scratch.
fn build<'a>(
    scene: &'a Scene,
    destination: &'a Arc<AccelerationStructure>,
    flags: Flags,
    geometries: &'a [Geometry<'a>],
) -> BuildDesc<'a> {
    BuildDesc {
        destination,
        mode: BuildMode::Build,
        flags,
        geometries,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    }
}

/// Builds the scene's triangle into `destination`.
fn build_triangle(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    destination: &Arc<AccelerationStructure>,
    flags: Flags,
) {
    let triangle = [scene.triangle()];
    // SAFETY: the vertices were written before submission, and the list
    // builds nothing else.
    unsafe { recorder.build_acceleration_structure(&build(scene, destination, flags, &triangle)) }
        .unwrap();
}

/// The end of the scene's scratch buffer, on the device's alignment but
/// short of `needed` bytes.
fn short_scratch(scene: &Scene, needed: u64, alignment: u64) -> BufferSlice<'_> {
    let short = (needed - 1) / alignment * alignment;
    BufferSlice {
        buffer: &scene.scratch,
        offset: scene.scratch.size() - short,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_builds_without_the_memory_they_need() {
    let Some(test) = ray_device("refuses_builds_without_the_memory_they_need") else {
        return;
    };
    let scene = Scene::new(&test);
    let flags = BUILD | Flags::ALLOW_UPDATE;
    let sizes = triangle_sizes(&test, &scene, flags);
    let fits = bottom_level(&scene, "fits", sizes.structure);
    let small = bottom_level(&scene, "small", sizes.structure - 1);
    let triangle = [scene.triangle()];
    let alignment = accel_limits(&test.device).unwrap().scratch_alignment;
    let misaligned = BufferSlice {
        buffer: &scene.scratch,
        offset: 1,
    };
    let short = short_scratch(&scene, sizes.build_scratch, alignment);
    let short_update = short_scratch(&scene, sizes.update_scratch, alignment);
    let into = build(&scene, &fits, flags, &triangle);
    let too_small = |what, size, needed| AccelError::TooSmall { what, size, needed };
    let cases = [
        (
            build(&scene, &small, flags, &triangle),
            too_small("the structure", sizes.structure - 1, sizes.structure),
        ),
        (
            BuildDesc {
                scratch: BufferSlice::whole(&scene.vertices),
                ..into
            },
            AccelError::Invalid("scratch needs STORAGE_BUFFER usage"),
        ),
        (
            BuildDesc {
                scratch: misaligned,
                ..into
            },
            AccelError::Unaligned {
                what: "scratch address",
                value: misaligned.address().unwrap(),
                alignment,
            },
        ),
        (
            BuildDesc {
                scratch: short,
                ..into
            },
            too_small("scratch", short.len(), sizes.build_scratch),
        ),
        (
            BuildDesc {
                mode: BuildMode::Update { source: &fits },
                scratch: short_update,
                ..into
            },
            too_small("scratch", short_update.len(), sizes.update_scratch),
        ),
    ];
    scene.run(|recorder| {
        build_triangle(recorder, &scene, &fits, flags);
        for (build, expected) in cases {
            // SAFETY: refused before recording.
            assert_refused(
                unsafe { recorder.build_acceleration_structure(&build) },
                expected,
            );
        }
    });
    drop((small, fits, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_bottom_levels_of_the_wrong_level() {
    let Some(test) = ray_device("refuses_bottom_levels_of_the_wrong_level") else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let other_top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let (triangle, instances) = ([scene.triangle()], [scene.instance_geometry()]);
    let below_bottom = BuildDesc {
        bottom_levels: &[&bottom],
        ..build(&scene, &bottom, BUILD, &triangle)
    };
    let below_top = BuildDesc {
        bottom_levels: &[&bottom, &other_top],
        ..build(&scene, &top, BUILD, &instances)
    };
    scene.run(|recorder| {
        // SAFETY: both are refused before recording.
        unsafe {
            assert_refused(
                recorder.build_acceleration_structure(&below_bottom),
                AccelError::Invalid("a bottom level instances nothing"),
            );
            assert_refused(
                recorder.build_acceleration_structure(&below_top),
                AccelError::Invalid("a top level instances bottom levels only"),
            );
        }
    });
    drop((other_top, top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_copies_their_structures_rule_out() {
    let Some(test) = ray_device("refuses_copies_their_structures_rule_out") else {
        return;
    };
    let scene = Scene::new(&test);
    let size = triangle_sizes(&test, &scene, BUILD).structure;
    let built = bottom_level(&scene, "built", size);
    let unbuilt = bottom_level(&scene, "unbuilt", size);
    let small = bottom_level(&scene, "small", size - 1);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let invalid = AccelError::Invalid;
    let small_copy = AccelError::TooSmall {
        what: "the copy's destination",
        size: size - 1,
        needed: size,
    };
    let cases = [
        (&built, &small, CopyMode::Clone, small_copy),
        (
            &built,
            &top,
            CopyMode::Clone,
            invalid("a copy keeps the structure's level"),
        ),
        (
            &unbuilt,
            &built,
            CopyMode::Clone,
            invalid("a copy needs a built source"),
        ),
        (
            &unbuilt,
            &built,
            CopyMode::Compact,
            invalid("compaction needs a built source"),
        ),
        (
            &built,
            &unbuilt,
            CopyMode::Compact,
            invalid("the source wasn't built with ALLOW_COMPACTION"),
        ),
    ];
    scene.run(|recorder| {
        build_triangle(recorder, &scene, &built, BUILD);
        for (source, destination, mode, expected) in cases {
            // SAFETY: refused before recording.
            let copied = unsafe { recorder.copy_acceleration_structure(source, destination, mode) };
            assert_refused(copied, expected);
        }
    });
    drop((top, small, unbuilt, built, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_property_queries_their_pool_or_structures_rule_out() {
    let Some(test) = ray_device("refuses_property_queries_their_pool_or_structures_rule_out")
    else {
        return;
    };
    let scene = Scene::new(&test);
    let size = triangle_sizes(&test, &scene, BUILD).structure;
    let built = bottom_level(&scene, "built", size);
    let unbuilt = bottom_level(&scene, "unbuilt", size);
    let pool = |kind| QueryPool::new(&test.device, "properties", kind, 2).unwrap();
    let occlusion = pool(QueryKind::Occlusion);
    let compacted = pool(QueryKind::AccelerationStructureCompactedSize);
    let serialized = pool(QueryKind::AccelerationStructureSerializationSize);
    let (one, two, none_built) = ([&built], [&built, &built], [&built, &unbuilt]);
    let past = "the queries run past the pool";
    let cases: [(&[&Arc<AccelerationStructure>], _, u32, &str); 8] = [
        (
            &[],
            &compacted,
            0,
            "a property query names at least one structure",
        ),
        (
            &one,
            &occlusion,
            0,
            "the pool doesn't hold acceleration structure properties",
        ),
        (&one, &serialized, 2, past),
        (&two, &serialized, 1, past),
        (&one, &serialized, u32::MAX, past),
        (
            &none_built,
            &serialized,
            0,
            "a property query needs a built structure",
        ),
        (
            &[&unbuilt],
            &compacted,
            0,
            "compaction needs a built source",
        ),
        (
            &one,
            &compacted,
            0,
            "the source wasn't built with ALLOW_COMPACTION",
        ),
    ];
    scene.run(|recorder| {
        build_triangle(recorder, &scene, &built, BUILD);
        for (structures, pool, first, why) in cases {
            // SAFETY: refused before recording.
            let written = unsafe {
                recorder.write_acceleration_structure_properties(structures, pool, first)
            };
            assert_refused(written, AccelError::Invalid(why));
        }
    });
    drop((serialized, compacted, occlusion, unbuilt, built, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_serialization_its_structures_or_memory_rule_out() {
    let Some(test) = ray_device("refuses_serialization_its_structures_or_memory_rule_out") else {
        return;
    };
    let scene = Scene::new(&test);
    let size = triangle_sizes(&test, &scene, BUILD).structure;
    let built = bottom_level(&scene, "built", size);
    let unbuilt = bottom_level(&scene, "unbuilt", size);
    let memory = BufferSlice::whole(&scene.scratch);
    let misaligned = BufferSlice {
        buffer: &scene.scratch,
        offset: 8,
    };
    let unaligned = |what| AccelError::Unaligned {
        what,
        value: misaligned.address().unwrap(),
        alignment: SERIAL_ALIGNMENT,
    };
    scene.run(|recorder| {
        build_triangle(recorder, &scene, &built, BUILD);
        // SAFETY: every command here is refused before recording.
        unsafe {
            assert_refused(
                recorder.serialize_acceleration_structure(&unbuilt, memory),
                AccelError::Invalid("only a built structure serializes"),
            );
            assert_refused(
                recorder.serialize_acceleration_structure(&built, misaligned),
                unaligned("the serialized memory"),
            );
            assert_refused(
                recorder.deserialize_acceleration_structure(misaligned, &unbuilt, &[]),
                unaligned("the serialized structure"),
            );
            assert_refused(
                recorder.deserialize_acceleration_structure(memory, &unbuilt, &[&built]),
                AccelError::Invalid("a bottom level instances nothing"),
            );
        }
    });
    drop((unbuilt, built, scene));
    test.finish();
}
