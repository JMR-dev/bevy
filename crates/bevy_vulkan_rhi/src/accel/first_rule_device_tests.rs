//! Device tests of which rule a size query or a command names when a build,
//! copy, query or serialization breaks two of them. Nothing here is
//! submitted: a list only records what it accepts.

use alloc::sync::Arc;

use ash::vk;

use super::test_checks::Mismatches;
use super::test_scene::{ray_device, Scene, BUILD, UNDEFINED_FLAGS, UPDATABLE};
use super::{
    accel_limits, build_sizes, AccelError, AccelerationStructure, BufferSlice, BuildDesc,
    BuildMode, Geometry, Indices, Level, Triangles, SERIAL_ALIGNMENT,
};
use crate::buffer::Buffer;
use crate::commands::{CommandRecorder, CopyMode};
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;
type Structure = Arc<AccelerationStructure>;

const INPUT_USAGE: AccelError =
    AccelError::Invalid("build inputs need ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY usage");
const ODD_STRIDE: AccelError = AccelError::Unaligned {
    what: "vertex stride",
    value: 13,
    alignment: 4,
};
const FORMS: AccelError = AccelError::Invalid(
    "an update keeps each geometry's flags, format, max vertex, index type and use of a transform",
);

/// The start of `buffer`, or the byte after it, whichever isn't a multiple
/// of `alignment`.
fn misaligned(buffer: &Arc<Buffer>, alignment: u64) -> BufferSlice<'_> {
    let address = buffer.device_address().unwrap();
    BufferSlice {
        buffer,
        offset: u64::from(address.is_multiple_of(alignment)),
    }
}

/// The scene's triangles with a stride that suits no format.
fn odd_stride(scene: &Scene) -> Triangles<'_> {
    Triangles {
        stride: 13,
        ..scene.triangles()
    }
}

/// Each of `triangles` as a geometry.
fn geometries<'a>(triangles: &[Triangles<'a>]) -> Vec<Geometry<'a>> {
    let geometries = triangles.iter().copied().map(Geometry::Triangles);
    geometries.collect()
}

/// A size query that breaks two rules, and the one it names.
type TwiceBroken<'a> = (&'static str, (Level, Flags), Vec<Geometry<'a>>, AccelError);

/// Queries whose first broken rule is checked before any input is read.
fn broken_before_inputs(scene: &Scene) -> Vec<TwiceBroken<'_>> {
    let triangles = scene.triangles();
    let one = |triangles| geometries(&[triangles]);
    let top = |flags| (Level::Top, flags);
    vec![
        (
            "unknown build flags, then the level's geometry",
            top(Flags::MOTION_NV),
            one(triangles),
            AccelError::Invalid("build flags are ones known here"),
        ),
        (
            "a feature that is off, then the level's geometry",
            top(Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT),
            one(triangles),
            AccelError::FeatureNotEnabled("micromap"),
        ),
        (
            "the level's geometry, then a stride",
            top(BUILD),
            one(odd_stride(scene)),
            AccelError::Invalid("a top level holds one instances geometry"),
        ),
        (
            "the vertex format, then the stride",
            (Level::Bottom, BUILD),
            one(Triangles {
                format: vk::Format::R64G64B64_SFLOAT,
                ..odd_stride(scene)
            }),
            AccelError::Invalid("the vertex format is one the device builds from"),
        ),
    ]
}

/// Queries whose second broken rule, or both, are about the inputs.
fn broken_inputs(scene: &Scene) -> Vec<TwiceBroken<'_>> {
    let triangles = scene.triangles();
    // The scratch buffer has an address, but isn't a build input.
    let no_input = BufferSlice::whole(&scene.scratch);
    let undefined = Triangles {
        flags: UNDEFINED_FLAGS,
        ..triangles
    };
    let unused_transform = Triangles {
        transform: Some(no_input),
        ..triangles
    };
    let boxes = misaligned(&scene.vertices, 8);
    let bottom = (Level::Bottom, BUILD);
    vec![
        (
            "a stride, then the usage of the vertices",
            bottom,
            geometries(&[Triangles {
                vertices: no_input,
                ..odd_stride(scene)
            }]),
            ODD_STRIDE,
        ),
        (
            "the second geometry's stride, then the first one's flags",
            bottom,
            geometries(&[undefined, odd_stride(scene)]),
            ODD_STRIDE,
        ),
        (
            "the first geometry's flags, then the second one's usage",
            bottom,
            geometries(&[undefined, unused_transform]),
            AccelError::Invalid("geometry flags are ones known here"),
        ),
        (
            "an address, then the geometry's flags",
            bottom,
            vec![Geometry::Aabbs {
                boxes,
                stride: 24,
                count: 1,
                flags: UNDEFINED_FLAGS,
            }],
            AccelError::Unaligned {
                what: "box address",
                value: boxes.address().unwrap(),
                alignment: 8,
            },
        ),
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_name_the_first_rule_a_build_breaks() {
    let Some(test) = ray_device("sizes_name_the_first_rule_a_build_breaks") else {
        return;
    };
    let scene = Scene::new(&test);
    let mut differences = Mismatches::default();
    let mut cases = broken_before_inputs(&scene);
    cases.extend(broken_inputs(&scene));
    for (name, (level, flags), geometries, expected) in cases {
        let sizes = build_sizes(&test.device, level, flags, &geometries);
        differences.refused(name, sizes, expected);
    }
    // The transform's usage is checked before the address of the indices.
    let indices = Indices {
        slice: misaligned(&scene.vertices, 2),
        index_type: vk::IndexType::UINT16,
    };
    let geometry = Geometry::Triangles(Triangles {
        indices: Some(indices),
        transform: Some(BufferSlice::whole(&scene.scratch)),
        ..scene.triangles()
    });
    let sizes = build_sizes(&test.device, Level::Bottom, BUILD, &[geometry]);
    differences.refused(
        "an input's usage, then another's address",
        sizes,
        INPUT_USAGE,
    );
    differences.assert_none();
    drop(scene);
    test.finish();
}

/// A build with the rule it names.
type BrokenBuild<'a> = (&'static str, BuildDesc<'a>, AccelError);

/// Updates that break two rules each: of the destination of `build`, which
/// is built as `build` says, or of `unbuilt`, which `below` holds too.
/// `reshaped` is geometry of another form that also suits no format.
fn broken_updates<'a>(
    build: BuildDesc<'a>,
    unbuilt: &'a Structure,
    below: &'a [&'a Structure],
    reshaped: &'a [Geometry<'a>],
) -> Vec<BrokenBuild<'a>> {
    let update = |source| BuildDesc {
        mode: BuildMode::Update { source },
        ..build
    };
    vec![
        (
            "bottom levels, then the source",
            BuildDesc {
                bottom_levels: below,
                ..update(unbuilt)
            },
            AccelError::Invalid("a bottom level instances nothing"),
        ),
        (
            "the source, then the flags",
            BuildDesc {
                flags: Flags::MOTION_NV,
                ..update(unbuilt)
            },
            AccelError::Invalid("an update needs a built source"),
        ),
        (
            "the flags an update keeps, then the forms",
            BuildDesc {
                flags: BUILD,
                geometries: reshaped,
                ..update(build.destination)
            },
            AccelError::Invalid("an update keeps the build's flags and counts"),
        ),
        (
            "the forms an update keeps, then the geometry",
            BuildDesc {
                geometries: reshaped,
                ..update(build.destination)
            },
            FORMS,
        ),
    ]
}

/// Builds like `build` that break two rules each, of which the second is
/// about memory: into `small`, a byte short of `size`, from the geometry
/// `odd`, or with scratch memory in the scene's vertex buffer.
fn broken_memory<'a>(
    scene: &'a Scene,
    build: BuildDesc<'a>,
    (small, size): (&'a Structure, u64),
    odd: &'a [Geometry<'a>],
) -> Vec<BrokenBuild<'a>> {
    let alignment = accel_limits(scene.allocator.device())
        .unwrap()
        .scratch_alignment;
    vec![
        (
            "the geometry, then the structure's size",
            BuildDesc {
                destination: small,
                geometries: odd,
                ..build
            },
            ODD_STRIDE,
        ),
        (
            "the structure's size, then the scratch memory's usage",
            BuildDesc {
                destination: small,
                scratch: BufferSlice::whole(&scene.vertices),
                ..build
            },
            AccelError::TooSmall {
                what: "the structure",
                size: size - 1,
                needed: size,
            },
        ),
        (
            "the scratch memory's usage, then its address",
            BuildDesc {
                scratch: misaligned(&scene.vertices, alignment.max(2)),
                ..build
            },
            AccelError::Invalid("scratch needs STORAGE_BUFFER usage"),
        ),
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn builds_name_the_first_rule_they_break() {
    let Some(test) = ray_device("builds_name_the_first_rule_they_break") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangle = [scene.triangle()];
    let size = build_sizes(&test.device, Level::Bottom, UPDATABLE, &triangle)
        .unwrap()
        .structure;
    let [built, unbuilt, small] = [("built", size), ("unbuilt", size), ("small", size - 1)]
        .map(|(name, size)| scene.bottom_level(name, size));
    let reshaped = [Geometry::Triangles(Triangles {
        format: vk::Format::R32G32_SFLOAT,
        ..odd_stride(&scene)
    })];
    let odd = [Geometry::Triangles(odd_stride(&scene))];
    let build = BuildDesc {
        destination: &built,
        mode: BuildMode::Build,
        flags: UPDATABLE,
        geometries: &triangle,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    };
    let below = [&unbuilt];
    let mut cases = broken_updates(build, &unbuilt, &below, &reshaped);
    cases.extend(broken_memory(&scene, build, (&small, size), &odd));
    let mut differences = Mismatches::default();
    drop(scene.list(|recorder| {
        // SAFETY: the list is never submitted.
        let recorded = unsafe { recorder.build_acceleration_structure(&build) };
        differences.accepted("the build that updates start from", recorded);
        for (name, broken, expected) in cases {
            // SAFETY: refused before recording.
            let built = unsafe { recorder.build_acceleration_structure(&broken) };
            differences.refused(name, built, expected);
        }
    }));
    differences.assert_none();
    drop((small, unbuilt, built, scene));
    test.finish();
}

/// Checks which rule a copy of the unbuilt `bottom` names, onto itself and
/// to `top`.
fn check_copies(
    recorder: &mut CommandRecorder<'_>,
    differences: &mut Mismatches,
    [bottom, top]: [&Structure; 2],
) {
    for mode in [CopyMode::Clone, CopyMode::Compact] {
        // SAFETY: both are refused before recording.
        let (onto_itself, to_another_level) = unsafe {
            (
                recorder.copy_acceleration_structure(bottom, bottom, mode),
                recorder.copy_acceleration_structure(bottom, top, mode),
            )
        };
        differences.refused(
            "an unbuilt structure copied onto itself",
            onto_itself,
            AccelError::Invalid("a copy's source and destination differ"),
        );
        differences.refused(
            "an unbuilt structure copied to another level",
            to_another_level,
            AccelError::Invalid("a copy keeps the structure's level"),
        );
    }
}

/// Checks which rule a property query names: of no structures, or of the
/// unbuilt `bottom`, into a pool of another kind or of one size.
fn check_queries(
    recorder: &mut CommandRecorder<'_>,
    differences: &mut Mismatches,
    bottom: &Structure,
    [occlusion, sizes]: [&Arc<QueryPool>; 2],
) {
    // SAFETY: all three are refused before recording.
    let (another_kind, none, past) = unsafe {
        (
            recorder.write_acceleration_structure_properties(&[], occlusion, 0),
            recorder.write_acceleration_structure_properties(&[], sizes, 2),
            recorder.write_acceleration_structure_properties(&[bottom], sizes, 1),
        )
    };
    differences.refused(
        "no structures and another kind of pool",
        another_kind,
        AccelError::Invalid("the pool doesn't hold acceleration structure properties"),
    );
    differences.refused(
        "no structures and a query past the pool",
        none,
        AccelError::Invalid("a property query names at least one structure"),
    );
    differences.refused(
        "an unbuilt structure and a query past the pool",
        past,
        AccelError::Invalid("the queries run past the pool"),
    );
}

/// Checks which rule serializing the unbuilt `bottom` to the misaligned
/// `memory` names, and deserializing from there with bottom levels that
/// the destination can't have.
fn check_serialization(
    recorder: &mut CommandRecorder<'_>,
    differences: &mut Mismatches,
    [bottom, top]: [&Structure; 2],
    memory: BufferSlice<'_>,
) {
    // SAFETY: all three are refused before recording.
    let (written, into_bottom, into_top) = unsafe {
        (
            recorder.serialize_acceleration_structure(bottom, memory),
            recorder.deserialize_acceleration_structure(memory, bottom, &[bottom]),
            recorder.deserialize_acceleration_structure(memory, top, &[top]),
        )
    };
    differences.refused(
        "an unbuilt structure serialized to a misaligned address",
        written,
        AccelError::Invalid("only a built structure serializes"),
    );
    differences.refused(
        "a bottom level with bottom levels, from a misaligned address",
        into_bottom,
        AccelError::Invalid("a bottom level instances nothing"),
    );
    differences.refused(
        "a top level with a top level, from a misaligned address",
        into_top,
        AccelError::Invalid("a top level instances bottom levels only"),
    );
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_queries_and_serialization_name_the_first_rule_they_break() {
    let name = "copies_queries_and_serialization_name_the_first_rule_they_break";
    let Some(test) = ray_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let pool = |kind| QueryPool::new(&test.device, "properties", kind, 1).unwrap();
    let occlusion = pool(QueryKind::Occlusion);
    let sizes = pool(QueryKind::AccelerationStructureSerializationSize);
    let memory = misaligned(&scene.scratch, SERIAL_ALIGNMENT);
    let mut differences = Mismatches::default();
    drop(scene.list(|recorder| {
        check_copies(recorder, &mut differences, [&bottom, &top]);
        check_queries(recorder, &mut differences, &bottom, [&occlusion, &sizes]);
        check_serialization(recorder, &mut differences, [&bottom, &top], memory);
    }));
    differences.assert_none();
    drop((sizes, occlusion, top, bottom, scene));
    test.finish();
}
