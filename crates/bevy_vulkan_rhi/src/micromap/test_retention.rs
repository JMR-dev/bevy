//! A check that a device test of micromaps makes as well: that a list keeps
//! the micromaps, structures, buffers and pools that its commands read or
//! write, until it is dropped. Two things that the structure's build uses
//! aren't watched, since they are the scene's, which outlives the check:
//! its vertices and its scratch memory. The retention test of structures
//! watches those of a build. Nothing here is submitted.

use alloc::sync::Arc;

use ash::vk;

use super::device_tests::{attached_triangle, Flags, Inputs, OPAQUE, TRIANGLES};
use super::test_checks::order_micromaps;
use super::{micromap_build_sizes, usage_counts, AttachedMicromap, Micromap, MicromapBuildDesc};
use crate::accel::test_checks::{from_aligned_address, Watched};
use crate::accel::test_scene::{Scene, BUILD, INPUT};
use crate::accel::{
    build_sizes, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Level,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CopyMode};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::test_support::TestDevice;

const FLAGS: Flags = Flags::PREFER_FAST_TRACE;
/// What the micromaps a list only reads are called, in the order of
/// [`Used::sources`].
const SOURCES: [&str; 6] = [
    "what a copy reads",
    "what a query sizes first",
    "what a query sizes second",
    "what is serialized",
    "what a structure's first geometry attaches",
    "what a structure's second geometry attaches",
];
/// What the micromaps a list writes are called, in the order of
/// [`Used::destinations`].
const DESTINATIONS: [&str; 3] = [
    "what a build writes",
    "what a copy writes",
    "what is deserialized into",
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

/// The scene's triangle twice, each time with one of `micromaps` attached
/// through the indices of the same place in `indices`.
fn attached_geometries<'a>(
    scene: &'a Scene,
    micromaps: [&'a Arc<Micromap>; 2],
    indices: &'a [Arc<Buffer>; 2],
    usage_counts: &'a [vk::MicromapUsageEXT],
) -> [Geometry<'a>; 2] {
    let attached = |micromap, indices| AttachedMicromap {
        micromap,
        indices: Some(from_aligned_address(indices)),
        base_triangle: 0,
        usage_counts,
    };
    let [first, second] = micromaps;
    [
        attached_triangle(scene, attached(first, &indices[0])),
        attached_triangle(scene, attached(second, &indices[1])),
    ]
}

/// Records a build of each of `micromaps` in a list that is dropped: what
/// was recorded into them stays, and nothing else keeps them.
fn record_builds(scene: &Scene, micromaps: &[Arc<Micromap>]) {
    let inputs = Inputs::new(scene, OPAQUE, &[]);
    drop(scene.list(|recorder| {
        for micromap in micromaps {
            order_micromaps(recorder);
            // SAFETY: the list is never submitted.
            unsafe { recorder.build_micromap(&inputs.build(scene, micromap, FLAGS)) }.unwrap();
        }
    }));
}

/// What one list's commands read and write. All of it is the check's own
/// but for the vertices and the scratch memory of the structure's build,
/// which are the scene's and aren't here.
struct Used {
    /// A micromap build's opacity data. Nothing else uses it.
    data: Arc<Buffer>,
    /// The same build's triangle array. Nothing else uses it.
    triangle_array: Arc<Buffer>,
    /// What the two geometries of the structure's build attach their
    /// micromaps through.
    indices: [Arc<Buffer>; 2],
    scratch: Arc<Buffer>,
    /// Where a serialization writes. Nothing else uses it.
    serialized_to: Arc<Buffer>,
    /// Where a deserialization reads. Nothing else uses it.
    deserialized_from: Arc<Buffer>,
    /// Read by a copy, a property query of two, a serialization and the
    /// two geometries of a structure's build.
    sources: [Arc<Micromap>; 6],
    /// Written by a build, the copy and a deserialization.
    destinations: [Arc<Micromap>; 3],
    structure: Arc<AccelerationStructure>,
    sizes: Arc<QueryPool>,
}

impl Used {
    fn new(test: &TestDevice, scene: &Scene) -> Self {
        let sizes = micromap_build_sizes(&test.device, &TRIANGLES, FLAGS).unwrap();
        let micromap = |name| Micromap::new(&scene.allocator, name, sizes.micromap).unwrap();
        let sources = SOURCES.map(micromap);
        record_builds(scene, &sources);
        let indices =
            ["own indices", "more own indices"].map(|name| own_buffer(scene, name, INPUT));
        let counts = usage_counts(&TRIANGLES);
        let attaching = attached_geometries(scene, [&sources[4], &sources[5]], &indices, &counts);
        let structure = build_sizes(&test.device, Level::Bottom, BUILD, &attaching)
            .unwrap()
            .structure;
        let input = vk::BufferUsageFlags::MICROMAP_BUILD_INPUT_READ_ONLY_EXT;
        let no_usage = vk::BufferUsageFlags::empty();
        let kind = QueryKind::MicromapSerializationSize;
        Self {
            data: own_buffer(scene, "own data", input),
            triangle_array: own_buffer(scene, "own triangle array", input),
            scratch: own_buffer(scene, "own scratch", vk::BufferUsageFlags::STORAGE_BUFFER),
            serialized_to: own_buffer(scene, "own serialized memory", no_usage),
            deserialized_from: own_buffer(scene, "own memory to deserialize", no_usage),
            destinations: DESTINATIONS.map(micromap),
            structure: scene.bottom_level("attaching", structure),
            sizes: QueryPool::new(&test.device, "sizes", kind, 2).unwrap(),
            indices,
            sources,
        }
    }

    /// A build of `destination` from the check's own data, triangle array
    /// and scratch memory.
    fn build<'a>(&'a self, destination: &'a Arc<Micromap>) -> MicromapBuildDesc<'a> {
        MicromapBuildDesc {
            destination,
            flags: FLAGS,
            triangles: &TRIANGLES,
            data: from_aligned_address(&self.data),
            triangle_array: from_aligned_address(&self.triangle_array),
            scratch: BufferSlice::whole(&self.scratch),
        }
    }

    /// A list with one command of each kind that reads or writes a
    /// micromap.
    fn list(&self, scene: &Scene) -> CommandList {
        let [copied, sized, also_sized, serialized, attached, also_attached] = &self.sources;
        let [built, copy, restored] = &self.destinations;
        let counts = usage_counts(&TRIANGLES);
        let both = [attached, also_attached];
        let geometries = attached_geometries(scene, both, &self.indices, &counts);
        let attaching = BuildDesc {
            destination: &self.structure,
            mode: BuildMode::Build,
            flags: BUILD,
            geometries: &geometries,
            scratch: BufferSlice::whole(&scene.scratch),
            bottom_levels: &[],
        };
        let written = from_aligned_address(&self.serialized_to);
        let read = from_aligned_address(&self.deserialized_from);
        scene.list(|recorder| {
            // SAFETY: the list is never submitted.
            unsafe {
                recorder.build_acceleration_structure(&attaching).unwrap();
                recorder.build_micromap(&self.build(built)).unwrap();
                order_micromaps(recorder);
                recorder
                    .copy_micromap(copied, copy, CopyMode::Clone)
                    .unwrap();
                let queried = [sized, also_sized];
                recorder
                    .write_micromap_properties(&queried, &self.sizes, 0)
                    .unwrap();
                recorder.serialize_micromap(serialized, written).unwrap();
                recorder.deserialize_micromap(read, restored).unwrap();
            }
        })
    }

    /// The buffers of the check's own, with what each is called.
    fn buffers(&self) -> [(&'static str, &Arc<Buffer>); 7] {
        [
            ("the opacity data", &self.data),
            ("the triangle array", &self.triangle_array),
            ("the first geometry's micromap indices", &self.indices[0]),
            ("the second geometry's micromap indices", &self.indices[1]),
            ("the scratch memory", &self.scratch),
            ("the memory a serialization writes", &self.serialized_to),
            (
                "the memory a deserialization reads",
                &self.deserialized_from,
            ),
        ]
    }

    fn watch(&self) -> Watched {
        let mut watched = Watched::default();
        for (name, buffer) in self.buffers() {
            watched.watch(name, buffer);
        }
        for (name, source) in SOURCES.into_iter().zip(&self.sources) {
            watched.watch(name, source);
        }
        for (name, destination) in DESTINATIONS.into_iter().zip(&self.destinations) {
            watched.watch(name, destination);
        }
        watched.watch("the structure that attaches", &self.structure);
        watched.watch("the query pool", &self.sizes);
        watched
    }
}

/// Checks that a list keeps the micromaps, structures, buffers and pools
/// that its commands read or write, until it is dropped. See [`Used`] for
/// the two that aren't watched.
pub(super) fn check_a_list_keeps_what_its_commands_use(test: &TestDevice, scene: &Scene) {
    let used = Used::new(test, scene);
    let list = used.list(scene);
    let watched = used.watch();
    drop(used);
    assert_eq!(watched.alive(), watched.names(), "while the list lives");
    drop(list);
    assert_eq!(watched.alive(), [""; 0], "once the list is dropped");
}
