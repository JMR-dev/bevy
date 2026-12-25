//! A check that a device test of micromaps makes as well: that a list keeps
//! every micromap, structure, buffer and pool that its commands read or
//! write, until it is dropped. Nothing here is submitted.

use alloc::sync::Arc;

use ash::vk;

use super::device_tests::{attached_triangle, Flags, Inputs, OPAQUE, TRIANGLES};
use super::test_checks::order_micromaps;
use super::{micromap_build_sizes, usage_counts, AttachedMicromap, Micromap, MicromapBuildDesc};
use crate::accel::test_checks::{from_aligned_address, Watched};
use crate::accel::test_scene::{Scene, BUILD, INPUT};
use crate::accel::{AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Level};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CopyMode};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::test_support::TestDevice;

const FLAGS: Flags = Flags::PREFER_FAST_TRACE;
/// What the micromaps a list only reads are called, in the order of
/// [`Used::sources`].
const SOURCES: [&str; 5] = [
    "what a copy reads",
    "what a query sizes first",
    "what a query sizes second",
    "what is serialized",
    "what a structure attaches",
];

/// A buffer of the check's own, with an address.
fn own_buffer(scene: &Scene, name: &str, usage: vk::BufferUsageFlags) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size: 1 << 20,
        usage: usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        memory: MemoryUsage::DeviceLocal,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&scene.allocator, &desc).unwrap()
}

/// The scene's triangle with `micromap` attached through `indices`.
fn attached_geometry<'a>(
    scene: &'a Scene,
    micromap: &'a Arc<Micromap>,
    indices: &'a Arc<Buffer>,
    usage_counts: &'a [vk::MicromapUsageEXT],
) -> Geometry<'a> {
    let attached = AttachedMicromap {
        micromap,
        indices: Some(from_aligned_address(indices)),
        base_triangle: 0,
        usage_counts,
    };
    attached_triangle(scene, attached)
}

/// Records a build of each of `micromaps` in a list that is dropped: what
/// was recorded into them stays, and nothing else keeps them.
fn record_builds(scene: &Scene, inputs: &Inputs, micromaps: &[Arc<Micromap>]) {
    drop(scene.list(|recorder| {
        for micromap in micromaps {
            order_micromaps(recorder);
            // SAFETY: the list is never submitted.
            unsafe { recorder.build_micromap(&inputs.build(scene, micromap, FLAGS)) }.unwrap();
        }
    }));
}

/// What one list's commands read and write, all of it the check's own.
struct Used {
    inputs: Inputs,
    indices: Arc<Buffer>,
    scratch: Arc<Buffer>,
    memory: Arc<Buffer>,
    /// Read by a copy, a property query of two, a serialization and a
    /// structure's build.
    sources: [Arc<Micromap>; 5],
    /// Written by a build, the copy and a deserialization.
    destinations: [Arc<Micromap>; 3],
    structure: Arc<AccelerationStructure>,
    sizes: Arc<QueryPool>,
}

impl Used {
    fn new(test: &TestDevice, scene: &Scene) -> Self {
        let inputs = Inputs::new(scene, OPAQUE, &[]);
        let sizes = micromap_build_sizes(&test.device, &TRIANGLES, FLAGS).unwrap();
        let micromap = |name| Micromap::new(&scene.allocator, name, sizes.micromap).unwrap();
        let sources = SOURCES.map(micromap);
        record_builds(scene, &inputs, &sources);
        let indices = own_buffer(scene, "own indices", INPUT);
        let counts = usage_counts(&TRIANGLES);
        let geometry = attached_geometry(scene, &sources[4], &indices, &counts);
        let structure = scene.structure(Level::Bottom, BUILD, geometry);
        let kind = QueryKind::MicromapSerializationSize;
        Self {
            scratch: own_buffer(scene, "own scratch", vk::BufferUsageFlags::STORAGE_BUFFER),
            memory: own_buffer(scene, "own memory", vk::BufferUsageFlags::empty()),
            destinations: ["built", "copy", "restored"].map(micromap),
            sizes: QueryPool::new(&test.device, "sizes", kind, 2).unwrap(),
            inputs,
            indices,
            sources,
            structure,
        }
    }

    /// A list with one command of each kind that reads or writes a
    /// micromap.
    fn list(&self, scene: &Scene) -> CommandList {
        let [copied, sized, also_sized, serialized, attached] = &self.sources;
        let [built, copy, restored] = &self.destinations;
        let counts = usage_counts(&TRIANGLES);
        let geometry = [attached_geometry(scene, attached, &self.indices, &counts)];
        let attaching = BuildDesc {
            destination: &self.structure,
            mode: BuildMode::Build,
            flags: BUILD,
            geometries: &geometry,
            scratch: BufferSlice::whole(&scene.scratch),
            bottom_levels: &[],
        };
        let build = MicromapBuildDesc {
            scratch: BufferSlice::whole(&self.scratch),
            ..self.inputs.build(scene, built, FLAGS)
        };
        let serial = from_aligned_address(&self.memory);
        let (written, read) = ([Access::MicromapSerialWrite], [Access::MicromapSerialRead]);
        scene.list(|recorder| {
            // SAFETY: the list is never submitted.
            unsafe {
                recorder.build_acceleration_structure(&attaching).unwrap();
                recorder.build_micromap(&build).unwrap();
                order_micromaps(recorder);
                recorder
                    .copy_micromap(copied, copy, CopyMode::Clone)
                    .unwrap();
                let both = [sized, also_sized];
                recorder
                    .write_micromap_properties(&both, &self.sizes, 0)
                    .unwrap();
                recorder.serialize_micromap(serialized, serial).unwrap();
                recorder.memory_barrier(&written, &read).unwrap();
                recorder.deserialize_micromap(serial, restored).unwrap();
            }
        })
    }

    fn watch(&self) -> Watched {
        let mut watched = Watched::default();
        watched.watch("the data and triangles", self.inputs.buffer());
        watched.watch("the attached micromap's indices", &self.indices);
        watched.watch("the scratch memory", &self.scratch);
        watched.watch("the serialized memory", &self.memory);
        for (name, source) in SOURCES.into_iter().zip(&self.sources) {
            watched.watch(name, source);
        }
        let destinations = [
            "what a build writes",
            "what a copy writes",
            "what is deserialized into",
        ];
        for (name, destination) in destinations.into_iter().zip(&self.destinations) {
            watched.watch(name, destination);
        }
        watched.watch("the structure that attaches", &self.structure);
        watched.watch("the query pool", &self.sizes);
        watched
    }
}

/// Checks that a list keeps every micromap, structure, buffer and pool that
/// its commands read or write, until it is dropped.
pub(super) fn check_a_list_keeps_what_its_commands_use(test: &TestDevice, scene: &Scene) {
    let used = Used::new(test, scene);
    let list = used.list(scene);
    let watched = used.watch();
    drop(used);
    assert_eq!(watched.alive(), watched.names(), "while the list lives");
    drop(list);
    assert_eq!(watched.alive(), [""; 0], "once the list is dropped");
}
