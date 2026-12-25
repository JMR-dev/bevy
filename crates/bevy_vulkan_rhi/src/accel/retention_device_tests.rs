//! Device tests that a list keeps every structure, buffer and pool that its
//! acceleration structure commands read or write, until it is dropped. The
//! lists are never submitted.

use alloc::sync::Arc;

use ash::vk;

use super::serial_device_tests::serial_buffer;
use super::test_checks::{from_aligned_address, Watched};
use super::test_scene::{order_builds, ray_device, Scene, INPUT, UPDATABLE};
use super::{
    build_sizes, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Indices,
    Level, Triangles,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CopyMode};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};

type Structure = Arc<AccelerationStructure>;

/// What the buffers of each geometry are called, in the order of
/// [`Inputs::buffers`].
const INPUTS: [[&str; 3]; 2] = [
    [
        "the first geometry's vertices",
        "the first geometry's indices",
        "the first geometry's transform",
    ],
    [
        "the second geometry's vertices",
        "the second geometry's indices",
        "the second geometry's transform",
    ],
];
/// What the structures a list only reads are called, in the order of
/// [`Used::sources`].
const SOURCES: [&str; 5] = [
    "what an update starts from",
    "what a copy reads",
    "what a query sizes first",
    "what a query sizes second",
    "what is serialized",
];
/// What the structures a list writes are called, in the order of
/// [`Used::destinations`].
const DESTINATIONS: [&str; 3] = [
    "what an update writes",
    "what a copy writes",
    "what is deserialized into",
];

fn buffer(
    scene: &Scene,
    name: &str,
    (size, usage): (u64, vk::BufferUsageFlags),
    memory: MemoryUsage,
) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&scene.allocator, &desc).unwrap()
}

/// One triangle's vertices, indices and transform, each in a buffer of the
/// test's own. Nothing builds from them on the device, so they hold
/// nothing.
struct Inputs {
    vertices: Arc<Buffer>,
    indices: Arc<Buffer>,
    transform: Arc<Buffer>,
}

impl Inputs {
    fn new(scene: &Scene) -> Self {
        // Room to start on an address that suits any input.
        let aligned = (64 + 256, INPUT);
        Self {
            vertices: buffer(scene, "own vertices", (36, INPUT), MemoryUsage::Upload),
            indices: buffer(scene, "own indices", aligned, MemoryUsage::Upload),
            transform: buffer(scene, "own transform", aligned, MemoryUsage::Upload),
        }
    }

    fn buffers(&self) -> [&Arc<Buffer>; 3] {
        [&self.vertices, &self.indices, &self.transform]
    }

    fn geometry<'a>(&'a self, scene: &'a Scene) -> Geometry<'a> {
        let indices = Indices {
            slice: from_aligned_address(&self.indices),
            index_type: vk::IndexType::UINT32,
        };
        Geometry::Triangles(Triangles {
            vertices: BufferSlice::whole(&self.vertices),
            indices: Some(indices),
            transform: Some(from_aligned_address(&self.transform)),
            ..scene.triangles()
        })
    }
}

/// Two triangle geometries, each from inputs of its own.
fn geometries<'a>(scene: &'a Scene, inputs: &'a [Inputs; 2]) -> [Geometry<'a>; 2] {
    inputs.each_ref().map(|inputs| inputs.geometry(scene))
}

/// What one list's commands read and write, all of it the test's own.
struct Used {
    /// What the two geometries of every build here read.
    inputs: [Inputs; 2],
    scratch: Arc<Buffer>,
    /// Where a serialization writes. Nothing else uses it.
    serialized_to: Arc<Buffer>,
    /// Where a deserialization reads. Nothing else uses it.
    deserialized_from: Arc<Buffer>,
    /// Read by an update, a copy, a property query of two and a
    /// serialization.
    sources: [Structure; 5],
    /// Written by the update, the copy and a deserialization.
    destinations: [Structure; 3],
    sizes: Arc<QueryPool>,
}

impl Used {
    fn new(scene: &Scene) -> Self {
        let device = scene.allocator.device();
        let inputs = [(); 2].map(|()| Inputs::new(scene));
        let both = geometries(scene, &inputs);
        let sizes = build_sizes(device, Level::Bottom, UPDATABLE, &both).unwrap();
        let structure = |name| scene.bottom_level(name, sizes.structure);
        let storage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let scratch = (1 << 20, storage);
        let kind = QueryKind::AccelerationStructureSerializationSize;
        Self {
            sources: SOURCES.map(structure),
            destinations: DESTINATIONS.map(structure),
            scratch: buffer(scene, "own scratch", scratch, MemoryUsage::DeviceLocal),
            serialized_to: serial_buffer(scene, 4096).0,
            deserialized_from: serial_buffer(scene, 4096).0,
            sizes: QueryPool::new(device, "sizes", kind, 2).unwrap(),
            inputs,
        }
    }

    /// A build from the test's own inputs, with its own scratch memory.
    fn build<'a>(
        &'a self,
        geometries: &'a [Geometry<'a>],
        destination: &'a Structure,
    ) -> BuildDesc<'a> {
        BuildDesc {
            destination,
            mode: BuildMode::Build,
            flags: UPDATABLE,
            geometries,
            scratch: BufferSlice::whole(&self.scratch),
            bottom_levels: &[],
        }
    }

    /// Builds the sources in a list that is dropped: what was recorded
    /// into them stays, and nothing else keeps them.
    fn record_sources(&self, scene: &Scene) {
        let both = geometries(scene, &self.inputs);
        drop(scene.list(|recorder| {
            for source in &self.sources {
                order_builds(recorder);
                // SAFETY: the list is never submitted.
                unsafe { recorder.build_acceleration_structure(&self.build(&both, source)) }
                    .unwrap();
            }
        }));
    }

    /// A list with one command of each kind that reads or writes a
    /// structure.
    fn list(&self, scene: &Scene) -> CommandList {
        let both = geometries(scene, &self.inputs);
        let [updated, copied, sized, also_sized, serialized] = &self.sources;
        let [update_into, copy_into, restored] = &self.destinations;
        let update = BuildDesc {
            mode: BuildMode::Update { source: updated },
            ..self.build(&both, update_into)
        };
        let written = from_aligned_address(&self.serialized_to);
        let read = from_aligned_address(&self.deserialized_from);
        scene.list(|recorder| {
            // SAFETY: the list is never submitted.
            unsafe {
                recorder.build_acceleration_structure(&update).unwrap();
                order_builds(recorder);
                recorder
                    .copy_acceleration_structure(copied, copy_into, CopyMode::Clone)
                    .unwrap();
                let queried = [sized, also_sized];
                recorder
                    .write_acceleration_structure_properties(&queried, &self.sizes, 0)
                    .unwrap();
                recorder
                    .serialize_acceleration_structure(serialized, written)
                    .unwrap();
                recorder
                    .deserialize_acceleration_structure(read, restored, &[])
                    .unwrap();
            }
        })
    }

    fn watch(&self) -> Watched {
        let mut watched = Watched::default();
        for (names, inputs) in INPUTS.into_iter().zip(&self.inputs) {
            for (name, buffer) in names.into_iter().zip(inputs.buffers()) {
                watched.watch(name, buffer);
            }
        }
        watched.watch("the scratch memory", &self.scratch);
        watched.watch("the memory a serialization writes", &self.serialized_to);
        watched.watch(
            "the memory a deserialization reads",
            &self.deserialized_from,
        );
        for (name, source) in SOURCES.into_iter().zip(&self.sources) {
            watched.watch(name, source);
        }
        for (name, destination) in DESTINATIONS.into_iter().zip(&self.destinations) {
            watched.watch(name, destination);
        }
        watched.watch("the query pool", &self.sizes);
        watched
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_list_keeps_what_its_commands_read_and_write_until_it_is_dropped() {
    let name = "a_list_keeps_what_its_commands_read_and_write_until_it_is_dropped";
    let Some(test) = ray_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    let used = Used::new(&scene);
    used.record_sources(&scene);
    let list = used.list(&scene);
    let watched = used.watch();
    drop(used);
    assert_eq!(watched.alive(), watched.names(), "while the list lives");
    drop(list);
    assert_eq!(watched.alive(), [""; 0], "once the list is dropped");
    drop(scene);
    test.finish();
}
