//! Device tests of what a recorded build, copy or deserialization leaves in
//! its destination, told by what later commands accept and refuse. The
//! lists that try them are never submitted, so each goes by what was
//! recorded alone.

use alloc::sync::Arc;

use ash::vk;

use super::serial_device_tests::serial_buffer;
use super::test_checks::Mismatches;
use super::test_scene::{order_builds, ray_device, Scene, BUILD};
use super::{
    accel_limits, build_sizes, AccelError, AccelerationStructure, BufferSlice, BuildDesc,
    BuildMode, Geometry, Level, Triangles, SERIAL_ALIGNMENT,
};
use crate::commands::{CommandRecorder, CopyMode};
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;
type Structure = Arc<AccelerationStructure>;

const UPDATABLE: Flags = Flags::from_raw(BUILD.as_raw() | Flags::ALLOW_UPDATE.as_raw());
const COMPACTABLE: Flags = Flags::from_raw(UPDATABLE.as_raw() | Flags::ALLOW_COMPACTION.as_raw());
const NOT_UPDATABLE: AccelError = AccelError::Invalid("the source wasn't built with ALLOW_UPDATE");
const NOT_COMPACTABLE: AccelError =
    AccelError::Invalid("the source wasn't built with ALLOW_COMPACTION");
const KEEPS_FLAGS_AND_COUNTS: AccelError =
    AccelError::Invalid("an update keeps the build's flags and counts");
const KEEPS_FORMS: AccelError = AccelError::Invalid(
    "an update keeps each geometry's flags, format, max vertex, index type and use of a transform",
);

/// A list being recorded that is never submitted, and how what its commands
/// said differs from what the test expects.
struct Trial<'a, 'pool> {
    recorder: &'a mut CommandRecorder<'pool>,
    differences: &'a mut Mismatches,
}

impl Trial<'_, '_> {
    /// Expects `build` to record, after every build before it.
    fn accepts_build(&mut self, what: &str, build: &BuildDesc<'_>) {
        order_builds(self.recorder);
        // SAFETY: the list is never submitted.
        let built = unsafe { self.recorder.build_acceleration_structure(build) };
        self.differences.accepted(what, built);
    }

    fn refuses_build(&mut self, what: &str, build: &BuildDesc<'_>, expected: AccelError) {
        // SAFETY: refused before recording, or else never submitted.
        let built = unsafe { self.recorder.build_acceleration_structure(build) };
        self.differences.refused(what, built, expected);
    }

    /// Expects the copy to record, after every build before it.
    fn accepts_copy(&mut self, what: &str, [source, destination]: [&Structure; 2], mode: CopyMode) {
        order_builds(self.recorder);
        // SAFETY: the list is never submitted.
        let copied = unsafe {
            self.recorder
                .copy_acceleration_structure(source, destination, mode)
        };
        self.differences.accepted(what, copied);
    }

    fn refuses_copy(
        &mut self,
        what: &str,
        ([source, destination], mode): ([&Structure; 2], CopyMode),
        expected: AccelError,
    ) {
        // SAFETY: refused before recording, or else never submitted.
        let copied = unsafe {
            self.recorder
                .copy_acceleration_structure(source, destination, mode)
        };
        self.differences.refused(what, copied, expected);
    }
}

/// Records with `record` into a list that is dropped, and fails if a
/// command said something else than expected.
fn try_recording(scene: &Scene, record: impl FnOnce(&mut Trial<'_, '_>)) {
    let mut differences = Mismatches::default();
    drop(scene.list(|recorder| {
        record(&mut Trial {
            recorder,
            differences: &mut differences,
        });
    }));
    differences.assert_none();
}

/// A build of `geometries` into `destination` with the scene's scratch.
fn build<'a>(
    scene: &'a Scene,
    geometries: &'a [Geometry<'a>],
    destination: &'a Structure,
    flags: Flags,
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

/// `build` as an update of `source`.
fn update_of<'a>(source: &'a Structure, build: BuildDesc<'a>) -> BuildDesc<'a> {
    let mode = BuildMode::Update { source };
    BuildDesc { mode, ..build }
}

fn bottom_level(scene: &Scene, size: u64) -> Structure {
    AccelerationStructure::new(&scene.allocator, "bottom", Level::Bottom, size).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn updates_go_by_how_their_source_was_built() {
    let Some(test) = ray_device("updates_go_by_how_their_source_was_built") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangle = [scene.triangle()];
    let Geometry::Triangles(triangles) = triangle[0] else {
        unreachable!("the scene's geometry is a triangle");
    };
    let none = [Geometry::Triangles(Triangles {
        count: 0,
        ..triangles
    })];
    let two = [triangle[0]; 2];
    let [built, fixed, unbuilt] = [UPDATABLE, BUILD, UPDATABLE]
        .map(|flags| scene.structure(Level::Bottom, flags, triangle[0]));
    let updatable = build(&scene, &triangle, &built, UPDATABLE);
    try_recording(&scene, |trial| {
        trial.accepts_build("a build that allows updates", &updatable);
        trial.accepts_build(
            "a build that allows none",
            &build(&scene, &triangle, &fixed, BUILD),
        );
        trial.refuses_build(
            "a source never built",
            &update_of(&unbuilt, updatable),
            AccelError::Invalid("an update needs a built source"),
        );
        let of_fixed = update_of(&fixed, build(&scene, &triangle, &fixed, BUILD));
        trial.refuses_build(
            "a source built without ALLOW_UPDATE",
            &of_fixed,
            NOT_UPDATABLE,
        );
        let changes = [
            ("other flags", build(&scene, &triangle, &built, COMPACTABLE)),
            ("another count", build(&scene, &none, &built, UPDATABLE)),
            ("more geometries", build(&scene, &two, &built, UPDATABLE)),
        ];
        for (name, changed) in changes {
            trial.refuses_build(name, &update_of(&built, changed), KEEPS_FLAGS_AND_COUNTS);
        }
        trial.accepts_build("the same flags and geometry", &update_of(&built, updatable));
        // An update into another structure leaves that one updatable too.
        let onward = build(&scene, &triangle, &unbuilt, UPDATABLE);
        trial.accepts_build("an update into another", &update_of(&built, onward));
        trial.accepts_build("an update of that one", &update_of(&unbuilt, onward));
    });
    drop((unbuilt, fixed, built, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn updates_keep_the_flags_of_boxes_and_instances() {
    let Some(test) = ray_device("updates_keep_the_flags_of_boxes_and_instances") else {
        return;
    };
    let scene = Scene::new(&test);
    // Never built on the device, so what the boxes hold doesn't matter.
    let address = scene.vertices.device_address().unwrap();
    let boxes = |flags| Geometry::Aabbs {
        boxes: BufferSlice {
            buffer: &scene.vertices,
            offset: address.next_multiple_of(8) - address,
        },
        stride: 24,
        count: 1,
        flags,
    };
    let instances = |flags| Geometry::Instances {
        instances: BufferSlice::whole(&scene.instances),
        count: 1,
        flags,
    };
    let (opaque, plain) = (vk::GeometryFlagsKHR::OPAQUE, vk::GeometryFlagsKHR::empty());
    let (opaque_boxes, plain_boxes) = ([boxes(opaque)], [boxes(plain)]);
    let (opaque_instances, plain_instances) = ([instances(opaque)], [instances(plain)]);
    let bottom = scene.structure(Level::Bottom, UPDATABLE, opaque_boxes[0]);
    let top = scene.structure(Level::Top, UPDATABLE, opaque_instances[0]);
    let below = [&bottom];
    try_recording(&scene, |trial| {
        let of_boxes = build(&scene, &opaque_boxes, &bottom, UPDATABLE);
        let of_instances = BuildDesc {
            bottom_levels: &below,
            ..build(&scene, &opaque_instances, &top, UPDATABLE)
        };
        trial.accepts_build("a bottom level of boxes", &of_boxes);
        trial.accepts_build("a top level", &of_instances);
        let changed = build(&scene, &plain_boxes, &bottom, UPDATABLE);
        trial.refuses_build(
            "other flags of boxes",
            &update_of(&bottom, changed),
            KEEPS_FORMS,
        );
        let changed = build(&scene, &plain_instances, &top, UPDATABLE);
        trial.refuses_build(
            "other flags of instances",
            &update_of(&top, changed),
            KEEPS_FORMS,
        );
        trial.accepts_build("the same boxes", &update_of(&bottom, of_boxes));
        trial.accepts_build("the same instances", &update_of(&top, of_instances));
    });
    drop((top, bottom, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_carry_how_their_source_was_built() {
    let Some(test) = ray_device("copies_carry_how_their_source_was_built") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangle = [scene.triangle()];
    let full = scene.structure(Level::Bottom, COMPACTABLE, triangle[0]);
    let (size, compacted_size) = (full.size(), full.size() - 8);
    let [clone, exact] = [(); 2].map(|()| bottom_level(&scene, size));
    let roomy = bottom_level(&scene, size + 8);
    let [compact, compact_clone, target] = [(); 3].map(|()| bottom_level(&scene, compacted_size));
    let kind = QueryKind::AccelerationStructureCompactedSize;
    let pool = QueryPool::new(&test.device, "compacted", kind, 1).unwrap();
    let too_small = AccelError::TooSmall {
        what: "the structure",
        size: compacted_size,
        needed: size,
    };
    try_recording(&scene, |trial| {
        let built = build(&scene, &triangle, &full, COMPACTABLE);
        trial.accepts_build("a build that allows compaction", &built);
        trial.accepts_copy("a clone", [&full, &clone], CopyMode::Clone);
        trial.accepts_copy(
            "compacting the clone",
            [&clone, &compact],
            CopyMode::Compact,
        );
        // SAFETY: the list is never submitted.
        let sized = unsafe {
            trial
                .recorder
                .write_acceleration_structure_properties(&[&clone], &pool, 0)
        };
        trial
            .differences
            .accepted("the clone's compacted size", sized);
        let in_place = build(&scene, &triangle, &clone, COMPACTABLE);
        trial.accepts_build("updating the clone", &update_of(&clone, in_place));
        let copies = [&compact, &compact_clone];
        trial.accepts_copy("a clone of the compacted copy", copies, CopyMode::Clone);
        // Only an update from a compacted source gets by with its size.
        let into_target = build(&scene, &triangle, &target, COMPACTABLE);
        trial.accepts_build(
            "an update from that clone into its size",
            &update_of(&compact_clone, into_target),
        );
        trial.refuses_build(
            "an update from the full structure into that size",
            &update_of(&full, into_target),
            too_small,
        );
        trial.refuses_build("a build into that size", &into_target, too_small);
        // A compacted size above the build's own doesn't raise what an
        // update needs.
        let roomier = [&full, &roomy];
        trial.accepts_copy(
            "compacting into more than a build needs",
            roomier,
            CopyMode::Compact,
        );
        let into_exact = build(&scene, &triangle, &exact, COMPACTABLE);
        trial.accepts_build(
            "an update from that copy into the build's size",
            &update_of(&roomy, into_exact),
        );
    });
    drop((pool, exact, roomy, target, compact_clone, compact, clone));
    drop((full, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_deserialized_structure_copies_and_serializes_but_is_never_updated_or_compacted() {
    let name = "a_deserialized_structure_copies_and_serializes_but_is_never_updated_or_compacted";
    let Some(test) = ray_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    let triangle = [scene.triangle()];
    let [restored, other] =
        [(); 2].map(|()| scene.structure(Level::Bottom, UPDATABLE, triangle[0]));
    let [(read, read_at), (written, written_at)] = [(); 2].map(|()| serial_buffer(&scene, 4096));
    let memory = |buffer, offset| BufferSlice { buffer, offset };
    let pool = |kind| QueryPool::new(&test.device, "properties", kind, 1).unwrap();
    let compacted = pool(QueryKind::AccelerationStructureCompactedSize);
    let serialized = pool(QueryKind::AccelerationStructureSerializationSize);
    try_recording(&scene, |trial| {
        let update = |structure| {
            let in_place = build(&scene, &triangle, structure, UPDATABLE);
            update_of(structure, in_place)
        };
        // SAFETY: the list is never submitted.
        let read = unsafe {
            let source = memory(&read, read_at);
            trial
                .recorder
                .deserialize_acceleration_structure(source, &restored, &[])
        };
        trial.differences.accepted("deserializing", read);
        trial.refuses_build("an update", &update(&restored), NOT_UPDATABLE);
        let compacting = ([&restored, &other], CopyMode::Compact);
        trial.refuses_copy("a compacting copy", compacting, NOT_COMPACTABLE);
        // SAFETY: as above.
        let (compacted, serialized, written) = unsafe {
            let recorder = &mut *trial.recorder;
            order_builds(recorder);
            let these = [&restored];
            (
                recorder.write_acceleration_structure_properties(&these, &compacted, 0),
                recorder.write_acceleration_structure_properties(&these, &serialized, 0),
                recorder.serialize_acceleration_structure(&restored, memory(&written, written_at)),
            )
        };
        let differences = &mut *trial.differences;
        differences.refused("its compacted size", compacted, NOT_COMPACTABLE);
        differences.accepted("its serialized size", serialized);
        differences.accepted("serializing it", written);
        trial.accepts_copy("a clone", [&restored, &other], CopyMode::Clone);
        trial.refuses_build("an update of the clone", &update(&other), NOT_UPDATABLE);
    });
    drop((serialized, compacted, written, read, other, restored, scene));
    test.finish();
}

/// The end of the scene's scratch buffer, on the device's alignment but
/// short of `needed` bytes.
fn short_scratch(scene: &Scene, needed: u64) -> BufferSlice<'_> {
    let alignment = accel_limits(scene.allocator.device())
        .unwrap()
        .scratch_alignment
        .max(1);
    let short = (needed - 1) / alignment * alignment;
    BufferSlice {
        buffer: &scene.scratch,
        offset: scene.scratch.size() - short,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_refused_write_leaves_its_destination_as_it_was() {
    let Some(test) = ray_device("a_refused_write_leaves_its_destination_as_it_was") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangle = [scene.triangle()];
    let [source, fresh, other] =
        [(); 3].map(|()| scene.structure(Level::Bottom, UPDATABLE, triangle[0]));
    let needed = |flags| {
        let sizes = build_sizes(&test.device, Level::Bottom, flags, &triangle).unwrap();
        sizes.build_scratch
    };
    // Refused by the last rule a build is checked against.
    let short_of_scratch = |destination, flags| {
        let scratch = short_scratch(&scene, needed(flags));
        let expected = AccelError::TooSmall {
            what: "scratch",
            size: scratch.len(),
            needed: needed(flags),
        };
        let build = build(&scene, &triangle, destination, flags);
        (BuildDesc { scratch, ..build }, expected)
    };
    let (memory, start) = serial_buffer(&scene, 4096);
    let misaligned = BufferSlice {
        buffer: &memory,
        offset: start + 8,
    };
    let unaligned = AccelError::Unaligned {
        what: "the serialized structure",
        value: misaligned.address().unwrap(),
        alignment: SERIAL_ALIGNMENT,
    };
    try_recording(&scene, |trial| {
        let built = build(&scene, &triangle, &source, UPDATABLE);
        trial.accepts_build("a build that allows updates", &built);
        let (short, expected) = short_of_scratch(&fresh, UPDATABLE);
        trial.refuses_build("a build short of scratch memory", &short, expected);
        let compacting = ([&source, &fresh], CopyMode::Compact);
        trial.refuses_copy("a compacting copy", compacting, NOT_COMPACTABLE);
        // SAFETY: refused before recording.
        let read = unsafe {
            trial
                .recorder
                .deserialize_acceleration_structure(misaligned, &fresh, &[])
        };
        trial
            .differences
            .refused("a deserialization", read, unaligned);
        let unbuilt = AccelError::Invalid("a copy needs a built source");
        trial.refuses_copy(
            "a copy from it",
            ([&fresh, &other], CopyMode::Clone),
            unbuilt,
        );
        let unbuilt = AccelError::Invalid("an update needs a built source");
        trial.refuses_build("an update from it", &update_of(&fresh, built), unbuilt);
        let (short, expected) = short_of_scratch(&source, BUILD);
        trial.refuses_build("a build over the source short of scratch", &short, expected);
        trial.accepts_build(
            "an update as the source was built",
            &update_of(&source, built),
        );
    });
    drop((memory, other, fresh, source, scene));
    test.finish();
}
