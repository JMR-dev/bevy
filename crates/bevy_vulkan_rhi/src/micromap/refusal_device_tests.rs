//! Device tests for the levels, sizes, usages and ranges micromap commands
//! and attachments refuse, each with the exact error.

use alloc::sync::Arc;

use ash::vk;

use super::device_tests::{
    attached_triangle, build_micromap, micromap_device, Flags, Inputs, INPUTS_SIZE, OPAQUE,
    TRIANGLES, TRIANGLE_ARRAY_OFFSET,
};
use super::test_checks::{
    check_attached_micromaps_and_indices, check_queries_name_the_first_rule_they_break,
    check_what_deserializing_leaves,
};
use super::{
    micromap_build_sizes, micromap_limits, usage_counts, AttachedMicromap, Micromap,
    MicromapBuildDesc, MicromapError, MicromapSizes, OpacityFormat,
};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::{accel_limits, build_sizes, AccelError, BufferSlice, Level};
use crate::commands::inside_rendering_tests::{assert_refused_inside_rendering, row};
use crate::commands::{CommandRecorder, CopyMode};
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};
use crate::test_support::TestDevice;

const PLAIN: Flags = Flags::PREFER_FAST_TRACE;

/// Asserts `result` is the refusal `expected`.
#[track_caller]
fn assert_refused<T: core::fmt::Debug>(result: Result<T, VulkanError>, expected: MicromapError) {
    assert!(
        matches!(&result, Err(VulkanError::Micromap(error)) if *error == expected),
        "expected {expected:?}, got {result:?}"
    );
}

/// One triangle of `format` split to `level`, as an attachment counts it.
fn usage(format: u32, level: u32) -> [vk::MicromapUsageEXT; 1] {
    [vk::MicromapUsageEXT {
        count: 1,
        subdivision_level: level,
        format,
    }]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_attachments_past_the_devices_levels() {
    let Some(test) = micromap_device("refuses_attachments_past_the_devices_levels") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let micromap = build_micromap(&scene, &inputs, PLAIN);
    let limits = micromap_limits(&test.device).unwrap();
    let raw = |format: OpacityFormat| u32::try_from(format.raw().as_raw()).unwrap();
    let (two, four) = (limits.max_two_state_level, limits.max_four_state_level);
    let past = |what, max: u32| MicromapError::Limit {
        what,
        value: u64::from(max) + 1,
        max: u64::from(max),
    };
    let cases = [
        (
            usage(raw(OpacityFormat::TwoState), two + 1),
            past("a two-state triangle's subdivision level", two),
        ),
        (
            usage(raw(OpacityFormat::FourState), four + 1),
            past("a four-state triangle's subdivision level", four),
        ),
    ];
    // A level is named whether or not the micromap is built.
    let unbuilt = Micromap::new(&scene.allocator, "unbuilt", micromap.size()).unwrap();
    for (usage_counts, expected) in cases {
        for micromap in [&micromap, &unbuilt] {
            let attached = AttachedMicromap {
                micromap,
                indices: None,
                base_triangle: 0,
                usage_counts: &usage_counts,
            };
            let geometry = [attached_triangle(&scene, attached)];
            let sizes = build_sizes(&test.device, Level::Bottom, BUILD, &geometry);
            assert_refused(sizes, expected);
        }
    }
    drop((unbuilt, micromap, inputs, scene));
    test.finish();
}

/// Builds the triangle's micromap into `destination`.
fn build_plain(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    inputs: &Inputs,
    destination: &Arc<Micromap>,
) {
    // SAFETY: the inputs were written before submission, and the list
    // builds nothing else.
    unsafe { recorder.build_micromap(&inputs.build(scene, destination, PLAIN)) }.unwrap();
}

/// The micromap's size and scratch size for the triangle.
fn triangle_sizes(test: &TestDevice) -> MicromapSizes {
    micromap_build_sizes(&test.device, &TRIANGLES, PLAIN).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_builds_whose_inputs_dont_fit() {
    let Some(test) = micromap_device("refuses_builds_whose_inputs_dont_fit") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let micromap = Micromap::new(&scene.allocator, "micromap", size).unwrap();
    let small = Micromap::new(&scene.allocator, "small", size - 1).unwrap();
    let build = inputs.build(&scene, &micromap, PLAIN);
    // Aligned as inputs are, but with none of the buffer left.
    let empty = inputs.at(INPUTS_SIZE);
    let misaligned = inputs.at(TRIANGLE_ARRAY_OFFSET + 1);
    let unusable = BufferSlice::whole(&scene.scratch);
    let usage = "micromap inputs need MICROMAP_BUILD_INPUT_READ_ONLY usage";
    let alignment = "micromap inputs start on 256 bytes";
    let with_data = |data| MicromapBuildDesc { data, ..build };
    let with_array = |triangle_array| MicromapBuildDesc {
        triangle_array,
        ..build
    };
    let cases = [
        (with_data(empty), "a triangle's data runs past the data"),
        (with_data(unusable), usage),
        (with_data(misaligned), alignment),
        (
            with_array(empty),
            "the triangle array is short of the triangles",
        ),
        (with_array(unusable), usage),
        (with_array(misaligned), alignment),
        (
            inputs.build(&scene, &small, PLAIN),
            "the micromap is smaller than the build needs",
        ),
        (
            MicromapBuildDesc {
                scratch: inputs.at(0),
                ..build
            },
            "scratch needs STORAGE_BUFFER usage",
        ),
    ];
    scene.run(|recorder| {
        for (build, why) in cases {
            // SAFETY: refused before recording.
            assert_refused(
                unsafe { recorder.build_micromap(&build) },
                MicromapError::Invalid(why),
            );
        }
    });
    drop((small, micromap, inputs, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_builds_short_of_scratch() {
    let Some(test) = micromap_device("refuses_builds_short_of_scratch") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let sizes = triangle_sizes(&test);
    let micromap = Micromap::new(&scene.allocator, "micromap", sizes.micromap).unwrap();
    let alignment = accel_limits(&test.device).unwrap().scratch_alignment;
    let short = (sizes.build_scratch - 1) / alignment * alignment;
    let build = MicromapBuildDesc {
        scratch: BufferSlice {
            buffer: &scene.scratch,
            offset: scene.scratch.size() - short,
        },
        ..inputs.build(&scene, &micromap, PLAIN)
    };
    let expected = AccelError::TooSmall {
        what: "scratch",
        size: short,
        needed: sizes.build_scratch,
    };
    scene.run(|recorder| {
        // SAFETY: refused before recording.
        let built = unsafe { recorder.build_micromap(&build) };
        assert!(
            matches!(&built, Err(VulkanError::Accel(error)) if *error == expected),
            "expected {expected:?}, got {built:?}"
        );
    });
    drop((micromap, inputs, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_copies_their_micromaps_rule_out() {
    let Some(test) = micromap_device("refuses_copies_their_micromaps_rule_out") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let micromap = |name, size| Micromap::new(&scene.allocator, name, size).unwrap();
    let built = micromap("built", size);
    let unbuilt = micromap("unbuilt", size);
    let small = micromap("small", size - 1);
    let cases = [
        (
            &built,
            &small,
            CopyMode::Clone,
            "the copy's destination is smaller than its source",
        ),
        (
            &unbuilt,
            &built,
            CopyMode::Clone,
            "a copy needs a built source",
        ),
        (
            &built,
            &unbuilt,
            CopyMode::Compact,
            "compaction needs a source built with ALLOW_COMPACTION",
        ),
        (
            &unbuilt,
            &built,
            CopyMode::Compact,
            "a copy needs a built source",
        ),
        (
            &unbuilt,
            &unbuilt,
            CopyMode::Compact,
            "a copy's source and destination differ",
        ),
    ];
    scene.run(|recorder| {
        build_plain(recorder, &scene, &inputs, &built);
        for (source, destination, mode, why) in cases {
            // SAFETY: refused before recording.
            let copied = unsafe { recorder.copy_micromap(source, destination, mode) };
            assert_refused(copied, MicromapError::Invalid(why));
        }
    });
    drop((small, unbuilt, built, inputs, scene));
    test.finish();
}

/// Also checks which rule a query names when it breaks two of them:
/// [`check_queries_name_the_first_rule_they_break`].
#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_property_queries_their_pool_or_micromaps_rule_out() {
    let Some(test) = micromap_device("refuses_property_queries_their_pool_or_micromaps_rule_out")
    else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let built = Micromap::new(&scene.allocator, "built", size).unwrap();
    let unbuilt = Micromap::new(&scene.allocator, "unbuilt", size).unwrap();
    let pool = |kind| QueryPool::new(&test.device, "properties", kind, 2).unwrap();
    let occlusion = pool(QueryKind::Occlusion);
    let compacted = pool(QueryKind::MicromapCompactedSize);
    let serialized = pool(QueryKind::MicromapSerializationSize);
    let (one, two, half_built) = ([&built], [&built, &built], [&built, &unbuilt]);
    let past = "the queries run past the pool";
    let cases: [(&[&Arc<Micromap>], _, u32, &str); 7] = [
        (
            &[],
            &serialized,
            0,
            "a property query names at least one micromap",
        ),
        (
            &one,
            &occlusion,
            0,
            "the pool doesn't hold micromap properties",
        ),
        (&one, &serialized, 2, past),
        (&two, &serialized, 1, past),
        (&one, &serialized, u32::MAX, past),
        (
            &half_built,
            &serialized,
            0,
            "a property query needs a built micromap",
        ),
        (
            &one,
            &compacted,
            0,
            "a compacted size needs a micromap built with ALLOW_COMPACTION",
        ),
    ];
    scene.run(|recorder| {
        build_plain(recorder, &scene, &inputs, &built);
        let pools = [&occlusion, &compacted, &serialized];
        check_queries_name_the_first_rule_they_break(recorder, half_built, pools);
        for (micromaps, pool, first, why) in cases {
            // SAFETY: refused before recording.
            let written = unsafe { recorder.write_micromap_properties(micromaps, pool, first) };
            assert_refused(written, MicromapError::Invalid(why));
        }
    });
    drop((serialized, compacted, occlusion, unbuilt, built));
    drop((inputs, scene));
    test.finish();
}

/// Also checks what a recorded deserialization leaves in its micromap:
/// [`check_what_deserializing_leaves`].
#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_serialization_its_micromap_or_memory_rule_out() {
    let Some(test) = micromap_device("refuses_serialization_its_micromap_or_memory_rule_out")
    else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let built = Micromap::new(&scene.allocator, "built", size).unwrap();
    let unbuilt = Micromap::new(&scene.allocator, "unbuilt", size).unwrap();
    let memory = BufferSlice::whole(&scene.scratch);
    let misaligned = BufferSlice {
        buffer: &scene.scratch,
        offset: 8,
    };
    let unaligned = MicromapError::Invalid("serialized micromaps start on 256 bytes");
    scene.run(|recorder| {
        build_plain(recorder, &scene, &inputs, &built);
        // SAFETY: every command here is refused before recording.
        unsafe {
            assert_refused(
                recorder.serialize_micromap(&unbuilt, memory),
                MicromapError::Invalid("only a built micromap serializes"),
            );
            assert_refused(recorder.serialize_micromap(&built, misaligned), unaligned);
            assert_refused(
                recorder.deserialize_micromap(misaligned, &unbuilt),
                unaligned,
            );
            // Unbuilt, and to a misaligned address: the micromap is named.
            assert_refused(
                recorder.serialize_micromap(&unbuilt, misaligned),
                MicromapError::Invalid("only a built micromap serializes"),
            );
        }
    });
    check_what_deserializing_leaves(&test, &scene, &inputs);
    drop((unbuilt, built, inputs, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rendering_refuses_micromap_commands() {
    let Some(test) = micromap_device("rendering_refuses_micromap_commands") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let micromap = Micromap::new(&scene.allocator, "micromap", size).unwrap();
    let kind = QueryKind::MicromapSerializationSize;
    let pool = QueryPool::new(&test.device, "sizes", kind, 1).unwrap();
    let misaligned = inputs.at(1);
    let build = MicromapBuildDesc {
        data: misaligned,
        ..inputs.build(&scene, &micromap, PLAIN)
    };
    let kind = "acceleration structure commands";
    // SAFETY: every command is refused before it records.
    let rows = unsafe {
        vec![
            row("build_micromap", kind, |recorder| {
                recorder.build_micromap(&build)
            }),
            row("copy_micromap", kind, |recorder| {
                recorder.copy_micromap(&micromap, &micromap, CopyMode::Clone)
            }),
            row("write_micromap_properties", kind, |recorder| {
                recorder.write_micromap_properties(&[], &pool, 0)
            }),
            row("serialize_micromap", kind, |recorder| {
                recorder.serialize_micromap(&micromap, misaligned)
            }),
            row("deserialize_micromap", kind, |recorder| {
                recorder.deserialize_micromap(misaligned, &micromap)
            }),
        ]
    };
    assert_refused_inside_rendering(&scene.timeline, rows);
    drop((pool, micromap, inputs, scene));
    test.finish();
}

/// Also checks which attachments a size query refuses for their micromap
/// or their indices, built or not: [`check_attached_micromaps_and_indices`].
#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_attachments_past_the_micromaps_triangles() {
    let Some(test) = micromap_device("refuses_attachments_past_the_micromaps_triangles") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let micromap = build_micromap(&scene, &inputs, PLAIN);
    let size = micromap.size();
    let copy = Micromap::new(&scene.allocator, "copy", size).unwrap();
    scene.run(|recorder| {
        // SAFETY: the micromap was built by the last submission, which the
        // host waited for.
        unsafe { recorder.copy_micromap(&micromap, &copy, CopyMode::Clone) }.unwrap();
    });
    let usage_counts = usage_counts(&TRIANGLES);
    for micromap in [&micromap, &copy] {
        // The micromap and the geometry have one triangle each.
        let attached = AttachedMicromap {
            micromap,
            indices: None,
            base_triangle: 1,
            usage_counts: &usage_counts,
        };
        let geometry = [attached_triangle(&scene, attached)];
        assert_refused(
            build_sizes(&test.device, Level::Bottom, BUILD, &geometry),
            MicromapError::Invalid("without indices, an attachment's triangles are the micromap's"),
        );
    }
    check_attached_micromaps_and_indices(&test, &scene, &inputs, &micromap);
    drop((copy, micromap, inputs, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_undefined_build_flags() {
    let Some(test) = micromap_device("refuses_undefined_build_flags") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let size = triangle_sizes(&test).micromap;
    let micromap = Micromap::new(&scene.allocator, "micromap", size).unwrap();
    let undefined = Flags::from_raw(1 << 31);
    let expected = MicromapError::Invalid("micromap build flags are ones known here");
    assert_refused(
        micromap_build_sizes(&test.device, &TRIANGLES, undefined),
        expected,
    );
    scene.run(|recorder| {
        // SAFETY: refused before recording.
        let built = unsafe { recorder.build_micromap(&inputs.build(&scene, &micromap, undefined)) };
        assert_refused(built, expected);
    });
    drop((micromap, inputs, scene));
    test.finish();
}
