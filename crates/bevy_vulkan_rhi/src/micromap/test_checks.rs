//! Checks that the device tests beside this file make as well, kept apart
//! so that those stay short: what a recorded deserialization leaves in a
//! micromap, and the attachments a size query refuses for their micromap
//! or indices. Nothing here is submitted.

use alloc::sync::Arc;

use super::device_tests::{attached_triangle, Flags, Inputs, TRIANGLES, TRIANGLE_ARRAY_OFFSET};
use super::{micromap_build_sizes, usage_counts, AttachedMicromap, Micromap, MicromapError};
use crate::accel::test_checks::{from_aligned_address, Mismatches};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::{build_sizes, AccelError, BufferSlice, Level};
use crate::barrier::Access;
use crate::commands::{CommandRecorder, CopyMode};
use crate::query::{QueryKind, QueryPool};
use crate::test_support::TestDevice;

const COMPACTABLE: Flags =
    Flags::from_raw(Flags::PREFER_FAST_TRACE.as_raw() | Flags::ALLOW_COMPACTION.as_raw());
const NO_COMPACTING_COPY: MicromapError =
    MicromapError::Invalid("compaction needs a source built with ALLOW_COMPACTION");
const NO_COMPACTED_SIZE: MicromapError =
    MicromapError::Invalid("a compacted size needs a micromap built with ALLOW_COMPACTION");
const UNBUILT: MicromapError = MicromapError::Invalid("an attached micromap is built first");
const INPUT_USAGE: AccelError =
    AccelError::Invalid("build inputs need ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY usage");

/// Orders micromap writes before the next command; a write covers its
/// reads too.
pub(super) fn order_micromaps(recorder: &mut CommandRecorder<'_>) {
    recorder
        .memory_barrier(&[Access::MicromapWrite], &[Access::MicromapWrite])
        .unwrap();
}

fn micromap(scene: &Scene, name: &str, size: u64) -> Arc<Micromap> {
    Micromap::new(&scene.allocator, name, size).unwrap()
}

/// Checks that a micromap built to allow compaction no longer does once a
/// deserialization into it is recorded, nor does a clone of it, while both
/// can still be copied and sized.
pub(super) fn check_what_deserializing_leaves(test: &TestDevice, scene: &Scene, inputs: &Inputs) {
    let sizes = micromap_build_sizes(&test.device, &TRIANGLES, COMPACTABLE).unwrap();
    let [restored, clone, other] =
        ["restored", "clone", "other"].map(|name| micromap(scene, name, sizes.micromap));
    let pool = |kind| QueryPool::new(&test.device, "properties", kind, 1).unwrap();
    let compacted = pool(QueryKind::MicromapCompactedSize);
    let serialized = pool(QueryKind::MicromapSerializationSize);
    let build = inputs.build(scene, &restored, COMPACTABLE);
    let mut differences = Mismatches::default();
    drop(scene.list(|recorder| {
        // SAFETY: the list is never submitted.
        unsafe {
            differences.accepted("a compactable build", recorder.build_micromap(&build));
            order_micromaps(recorder);
            let sized = recorder.write_micromap_properties(&[&restored], &compacted, 0);
            differences.accepted("its compacted size", sized);
            order_micromaps(recorder);
            let read =
                recorder.deserialize_micromap(from_aligned_address(&scene.scratch), &restored);
            differences.accepted("deserializing over it", read);
            order_micromaps(recorder);
            let sized = recorder.write_micromap_properties(&[&restored], &compacted, 0);
            differences.refused("its compacted size afterward", sized, NO_COMPACTED_SIZE);
            let copied = recorder.copy_micromap(&restored, &other, CopyMode::Compact);
            differences.refused("a compacting copy", copied, NO_COMPACTING_COPY);
            let sized = recorder.write_micromap_properties(&[&restored], &serialized, 0);
            differences.accepted("its serialized size", sized);
            let copied = recorder.copy_micromap(&restored, &clone, CopyMode::Clone);
            differences.accepted("a clone", copied);
            let copied = recorder.copy_micromap(&clone, &other, CopyMode::Compact);
            differences.refused("compacting the clone", copied, NO_COMPACTING_COPY);
        }
    }));
    differences.assert_none();
}

/// A micromap that a deserialization was recorded into, so that how many
/// triangles it holds isn't known.
fn deserialized(scene: &Scene, size: u64) -> Arc<Micromap> {
    let restored = micromap(scene, "restored", size);
    drop(scene.list(|recorder| {
        // SAFETY: the list is never submitted.
        unsafe { recorder.deserialize_micromap(from_aligned_address(&scene.scratch), &restored) }
            .unwrap();
    }));
    restored
}

/// Checks the attachments of `built`, of an unbuilt micromap and of a
/// deserialized one that a size query refuses for the micromap or its
/// indices, and which of two such faults it names.
pub(super) fn check_attached_micromaps_and_indices(
    test: &TestDevice,
    scene: &Scene,
    inputs: &Inputs,
    built: &Arc<Micromap>,
) {
    let unbuilt = micromap(scene, "unbuilt", built.size());
    let restored = deserialized(scene, built.size());
    let usage_counts = usage_counts(&TRIANGLES);
    let sizes = |micromap, indices, base_triangle| {
        let attached = AttachedMicromap {
            micromap,
            indices,
            base_triangle,
            usage_counts: &usage_counts,
        };
        let geometry = [attached_triangle(scene, attached)];
        build_sizes(&test.device, Level::Bottom, BUILD, &geometry)
    };
    let aligned = inputs.at(TRIANGLE_ARRAY_OFFSET);
    let odd = inputs.at(TRIANGLE_ARRAY_OFFSET + 2);
    // The scratch buffer has an address, but isn't a build input.
    let no_input = BufferSlice::whole(&scene.scratch);
    let unaligned = AccelError::Unaligned {
        what: "micromap index address",
        value: odd.address().unwrap(),
        alignment: 4,
    };
    let mut differences = Mismatches::default();
    differences.refused("an unbuilt micromap", sizes(&unbuilt, None, 0), UNBUILT);
    differences.refused(
        "indices at an odd address",
        sizes(built, Some(odd), 0),
        unaligned,
    );
    let unusable = sizes(built, Some(no_input), 0);
    differences.refused("indices that aren't a build input", unusable, INPUT_USAGE);
    let both = sizes(&unbuilt, Some(odd), 0);
    differences.refused("an unbuilt micromap, then the address", both, UNBUILT);
    let both = sizes(&unbuilt, Some(no_input), 0);
    differences.refused("the indices' usage, then the micromap", both, INPUT_USAGE);
    // Indices may name any triangle, and a deserialized micromap may hold any.
    differences.accepted(
        "indices and a base triangle",
        sizes(built, Some(aligned), 7),
    );
    differences.accepted("a deserialized micromap", sizes(&restored, None, 1));
    differences.assert_none();
}
