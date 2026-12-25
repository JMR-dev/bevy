//! Device tests that a list keeps every structure, buffer and pool that its
//! acceleration structure commands read or write, until it is dropped. The
//! lists are never submitted.

use alloc::sync::Arc;

use ash::vk;

use super::serial_device_tests::serial_buffer;
use super::test_checks::{from_aligned_address, Watched};
use super::test_scene::{order_builds, ray_device, Scene, BUILD, INPUT};
use super::{
    AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Indices, Level, Triangles,
};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CopyMode};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;
type Structure = Arc<AccelerationStructure>;

const UPDATABLE: Flags = Flags::from_raw(BUILD.as_raw() | Flags::ALLOW_UPDATE.as_raw());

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

    fn geometry<'a>(&'a self, scene: &'a Scene) -> [Geometry<'a>; 1] {
        let Geometry::Triangles(triangles) = scene.triangle() else {
            unreachable!("the scene's geometry is a triangle");
        };
        let indices = Indices {
            slice: from_aligned_address(&self.indices),
            index_type: vk::IndexType::UINT32,
        };
        [Geometry::Triangles(Triangles {
            vertices: BufferSlice::whole(&self.vertices),
            indices: Some(indices),
            transform: Some(from_aligned_address(&self.transform)),
            ..triangles
        })]
    }
}

/// What one list's commands read and write, all of it the test's own.
struct Used {
    inputs: Inputs,
    scratch: Arc<Buffer>,
    memory: Arc<Buffer>,
    memory_start: u64,
    /// Read by an update, a copy, a property query of two and a
    /// serialization.
    sources: [Structure; 5],
    /// Written by the update, the copy and a deserialization.
    destinations: [Structure; 3],
    sizes: Arc<QueryPool>,
}

impl Used {
    fn new(scene: &Scene) -> Self {
        let inputs = Inputs::new(scene);
        let storage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let scratch = (1 << 20, storage);
        let structure = || scene.structure(Level::Bottom, UPDATABLE, inputs.geometry(scene)[0]);
        let (sources, destinations) =
            ([(); 5].map(|()| structure()), [(); 3].map(|()| structure()));
        let (memory, memory_start) = serial_buffer(scene, 4096);
        let kind = QueryKind::AccelerationStructureSerializationSize;
        Self {
            inputs,
            scratch: buffer(scene, "own scratch", scratch, MemoryUsage::DeviceLocal),
            memory,
            memory_start,
            sources,
            destinations,
            sizes: QueryPool::new(scene.allocator.device(), "sizes", kind, 2).unwrap(),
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
        let geometry = self.inputs.geometry(scene);
        drop(scene.list(|recorder| {
            for source in &self.sources {
                order_builds(recorder);
                // SAFETY: the list is never submitted.
                unsafe { recorder.build_acceleration_structure(&self.build(&geometry, source)) }
                    .unwrap();
            }
        }));
    }

    /// A list with one command of each kind that reads or writes a
    /// structure.
    fn list(&self, scene: &Scene) -> CommandList {
        let geometry = self.inputs.geometry(scene);
        let [updated, copied, sized, also_sized, serialized] = &self.sources;
        let [update_into, copy_into, restored] = &self.destinations;
        let memory = BufferSlice {
            buffer: &self.memory,
            offset: self.memory_start,
        };
        let update = BuildDesc {
            mode: BuildMode::Update { source: updated },
            ..self.build(&geometry, update_into)
        };
        let (written, read) = (
            [Access::AccelerationStructureSerialWrite],
            [Access::AccelerationStructureSerialRead],
        );
        scene.list(|recorder| {
            // SAFETY: the list is never submitted.
            unsafe {
                recorder.build_acceleration_structure(&update).unwrap();
                order_builds(recorder);
                recorder
                    .copy_acceleration_structure(copied, copy_into, CopyMode::Clone)
                    .unwrap();
                let both = [sized, also_sized];
                recorder
                    .write_acceleration_structure_properties(&both, &self.sizes, 0)
                    .unwrap();
                recorder
                    .serialize_acceleration_structure(serialized, memory)
                    .unwrap();
                recorder.memory_barrier(&written, &read).unwrap();
                recorder
                    .deserialize_acceleration_structure(memory, restored, &[])
                    .unwrap();
            }
        })
    }

    fn watch(&self) -> Watched {
        let mut watched = Watched::default();
        watched.watch("the vertices", &self.inputs.vertices);
        watched.watch("the indices", &self.inputs.indices);
        watched.watch("the transform", &self.inputs.transform);
        watched.watch("the scratch memory", &self.scratch);
        watched.watch("the serialized memory", &self.memory);
        let sources = [
            "what an update starts from",
            "what a copy reads",
            "what a query sizes first",
            "what a query sizes second",
            "what is serialized",
        ];
        for (name, source) in sources.into_iter().zip(&self.sources) {
            watched.watch(name, source);
        }
        let destinations = [
            "what an update writes",
            "what a copy writes",
            "what is deserialized into",
        ];
        for (name, destination) in destinations.into_iter().zip(&self.destinations) {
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
