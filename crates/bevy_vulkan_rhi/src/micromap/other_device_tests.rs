//! Device tests that micromap commands, and structure builds with a
//! micromap attached, refuse objects made on another device.

use alloc::sync::Arc;

use super::device_tests::{
    attached_triangle, micromap_device, micromap_request, Flags, Inputs, OPAQUE, TRIANGLES,
};
use super::{
    attached_usage_counts, micromap_build_sizes, AttachedMicromap, Micromap, MicromapBuildDesc,
    MicromapError, OpacityIndex,
};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::{build_sizes, BufferSlice, BuildDesc, BuildMode, Geometry, Level};
use crate::commands::{CommandError, CommandPool, CopyMode};
use crate::device::DeviceShared;
use crate::query::{QueryKind, QueryPool};
use crate::test_fixture::assert_refused;

const BUFFER: CommandError = CommandError::Invalid("the buffer is from another device");
const MICROMAP: CommandError = CommandError::Invalid("the micromap is from another device");
const POOL: CommandError = CommandError::Invalid("the query pool is from another device");

/// What micromap commands take, all made on one device.
struct Objects {
    scene: Scene,
    inputs: Inputs,
    micromap: Arc<Micromap>,
    sizes: Arc<QueryPool>,
}

impl Objects {
    fn on(device: &Arc<DeviceShared>) -> Self {
        let scene = Scene::on(device);
        let size = micromap_build_sizes(device, &TRIANGLES, Flags::empty())
            .unwrap()
            .micromap;
        let kind = QueryKind::MicromapSerializationSize;
        Self {
            inputs: Inputs::new(&scene, OPAQUE, &[]),
            micromap: Micromap::new(&scene.allocator, "micromap", size).unwrap(),
            sizes: QueryPool::new(device, "sizes", kind, 1).unwrap(),
            scene,
        }
    }

    fn build(&self) -> MicromapBuildDesc<'_> {
        self.inputs
            .build(&self.scene, &self.micromap, Flags::empty())
    }

    fn scratch(&self) -> BufferSlice<'_> {
        BufferSlice::whole(&self.scene.scratch)
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn micromap_commands_refuse_another_devices_objects() {
    let Some(test) = micromap_device("micromap_commands_refuse_another_devices_objects") else {
        return;
    };
    let another = test.another_device_with(&micromap_request());
    let (own, foreign) = (Objects::on(&test.device), Objects::on(&another));
    let (ours, theirs) = (own.build(), foreign.build());
    let builds = [
        (
            MicromapBuildDesc {
                destination: theirs.destination,
                ..ours
            },
            MICROMAP,
        ),
        (
            MicromapBuildDesc {
                data: theirs.data,
                ..ours
            },
            BUFFER,
        ),
        (
            MicromapBuildDesc {
                triangle_array: theirs.triangle_array,
                ..ours
            },
            BUFFER,
        ),
        (
            MicromapBuildDesc {
                scratch: theirs.scratch,
                ..ours
            },
            BUFFER,
        ),
    ];
    let (our_map, their_map) = (&own.micromap, &foreign.micromap);
    let mut pool = CommandPool::new(&own.scene.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        for (build, refusal) in builds {
            assert_refused(recorder.build_micromap(&build), refusal);
        }
        for (source, destination) in [(their_map, our_map), (our_map, their_map)] {
            let copied = recorder.copy_micromap(source, destination, CopyMode::Clone);
            assert_refused(copied, MICROMAP);
        }
        let sized = recorder.write_micromap_properties(&[their_map], &own.sizes, 0);
        assert_refused(sized, MICROMAP);
        let sized = recorder.write_micromap_properties(&[our_map], &foreign.sizes, 0);
        assert_refused(sized, POOL);
        let serialized = recorder.serialize_micromap(their_map, own.scratch());
        assert_refused(serialized, MICROMAP);
        let serialized = recorder.serialize_micromap(our_map, foreign.scratch());
        assert_refused(serialized, BUFFER);
        let read = recorder.deserialize_micromap(foreign.scratch(), our_map);
        assert_refused(read, BUFFER);
        let read = recorder.deserialize_micromap(own.scratch(), their_map);
        assert_refused(read, MICROMAP);
    }
    drop(recorder.finish().unwrap());
    drop((pool, own, foreign, another));
    test.finish();
}

/// Also checks that the size query of such a build refuses it:
/// [`check_size_query_refuses`].
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn structure_builds_refuse_another_devices_micromap() {
    let Some(test) = micromap_device("structure_builds_refuse_another_devices_micromap") else {
        return;
    };
    let another = test.another_device_with(&micromap_request());
    let (own, foreign) = (Objects::on(&test.device), Objects::on(&another));
    let scene = &own.scene;
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let usage_counts = attached_usage_counts(&[OpacityIndex::Triangle(0)], &TRIANGLES).unwrap();
    let attach = |micromap| {
        let attached = AttachedMicromap {
            micromap,
            indices: None,
            base_triangle: 0,
            usage_counts: &usage_counts,
        };
        attached_triangle(scene, attached)
    };
    // The device's own micromap comes first, so that looking at the first
    // attachment alone finds nothing wrong.
    let geometries = [attach(&own.micromap), attach(&foreign.micromap)];
    let build = BuildDesc {
        destination: &bottom,
        mode: BuildMode::Build,
        flags: BUILD,
        geometries: &geometries,
        scratch: own.scratch(),
        bottom_levels: &[],
    };
    let mut pool = CommandPool::new(&scene.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and the refusal records nothing.
    let built = unsafe { recorder.build_acceleration_structure(&build) };
    assert_refused(built, MICROMAP);
    drop(recorder.finish().unwrap());
    check_size_query_refuses(&test.device, [&own, &foreign], &geometries);
    drop((pool, bottom, own, foreign, another));
    test.finish();
}

/// Checks a size query on `device` refuses `geometries`, which attach the
/// micromap of `own`, made on that device, and then the one of `foreign`.
/// It would hand the driver both, but names whatever else is wrong first:
/// here that nothing is built into the foreign one yet.
fn check_size_query_refuses(
    device: &Arc<DeviceShared>,
    [own, foreign]: [&Objects; 2],
    geometries: &[Geometry<'_>],
) {
    let record_build = |objects: &Objects| {
        drop(objects.scene.list(|recorder| {
            // SAFETY: the list is never submitted.
            unsafe { recorder.build_micromap(&objects.build()) }.unwrap();
        }));
    };
    let sizes = || build_sizes(device, Level::Bottom, BUILD, geometries);
    record_build(own);
    let unbuilt = MicromapError::Invalid("an attached micromap is built first");
    assert_refused(sizes(), unbuilt);
    record_build(foreign);
    let refusal = MicromapError::Invalid("the micromap is from another device");
    assert_refused(sizes(), refusal);
}
