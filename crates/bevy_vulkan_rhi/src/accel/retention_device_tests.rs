//! Device tests that a list keeps every structure, buffer and pool that its
//! acceleration structure commands read or write, until it is dropped. The
//! lists are never submitted.

use alloc::sync::Arc;

use ash::vk;

use super::serial_device_tests::serial_buffer;
use super::test_checks::Watched;
use super::test_scene::{order_builds, ray_device, Scene, BUILD, INPUT};
use super::{AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Geometry, Level, Triangles};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CopyMode};
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};

type Flags = vk::BuildAccelerationStructureFlagsKHR;
type Structure = Arc<AccelerationStructure>;

const UPDATABLE: Flags = Flags::from_raw(BUILD.as_raw() | Flags::ALLOW_UPDATE.as_raw());

/// What one list's commands read and write, all of it the test's own.
struct Used {
    vertices: Arc<Buffer>,
    scratch: Arc<Buffer>,
    memory: Arc<Buffer>,
    memory_start: u64,
    /// Read by an update, a copy, a property query and a serialization.
    sources: [Structure; 4],
    /// Written by the update, the copy and a deserialization.
    destinations: [Structure; 3],
    sizes: Arc<QueryPool>,
}

impl Used {
    fn new(scene: &Scene) -> Self {
        let buffer = |name, size, usage, memory| {
            let desc = BufferDesc {
                name,
                size,
                usage,
                memory,
                lifetime: Lifetime::General,
                priority: None,
            };
            Buffer::new(&scene.allocator, &desc).unwrap()
        };
        let storage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let structure = || scene.structure(Level::Bottom, UPDATABLE, scene.triangle());
        let (memory, memory_start) = serial_buffer(scene, 4096);
        let kind = QueryKind::AccelerationStructureSerializationSize;
        Self {
            vertices: buffer("own vertices", 36, INPUT, MemoryUsage::Upload),
            scratch: buffer("own scratch", 1 << 20, storage, MemoryUsage::DeviceLocal),
            memory,
            memory_start,
            sources: [(); 4].map(|()| structure()),
            destinations: [(); 3].map(|()| structure()),
            sizes: QueryPool::new(scene.allocator.device(), "sizes", kind, 1).unwrap(),
        }
    }

    /// A build of the triangle in the test's own vertices, with its own
    /// scratch memory.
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

    fn triangle<'a>(&'a self, scene: &'a Scene) -> [Geometry<'a>; 1] {
        let Geometry::Triangles(triangles) = scene.triangle() else {
            unreachable!("the scene's geometry is a triangle");
        };
        [Geometry::Triangles(Triangles {
            vertices: BufferSlice::whole(&self.vertices),
            ..triangles
        })]
    }

    /// Builds the sources in a list that is dropped: what was recorded
    /// into them stays, and nothing else keeps them.
    fn record_sources(&self, scene: &Scene) {
        let triangle = self.triangle(scene);
        drop(scene.list(|recorder| {
            for source in &self.sources {
                order_builds(recorder);
                // SAFETY: the list is never submitted.
                unsafe { recorder.build_acceleration_structure(&self.build(&triangle, source)) }
                    .unwrap();
            }
        }));
    }

    /// A list with one command of each kind that reads or writes a
    /// structure.
    fn list(&self, scene: &Scene) -> CommandList {
        let triangle = self.triangle(scene);
        let [updated, copied, sized, serialized] = &self.sources;
        let [update_into, copy_into, restored] = &self.destinations;
        let memory = BufferSlice {
            buffer: &self.memory,
            offset: self.memory_start,
        };
        let update = BuildDesc {
            mode: BuildMode::Update { source: updated },
            ..self.build(&triangle, update_into)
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
                recorder
                    .write_acceleration_structure_properties(&[sized], &self.sizes, 0)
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
        watched.watch("the vertices", &self.vertices);
        watched.watch("the scratch memory", &self.scratch);
        watched.watch("the serialized memory", &self.memory);
        let sources = [
            "what an update starts from",
            "what a copy reads",
            "what a query sizes",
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
