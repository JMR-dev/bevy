//! Device tests for opacity micromaps: one triangle's micromap built on
//! the device, attached to the scene's bottom level, and traced by ray
//! queries; compacted, copied and sized; and the builds, copies and
//! attachments the checks refuse.

use alloc::sync::Arc;

use ash::vk;

use super::test_retention::check_a_list_keeps_what_its_commands_use;
use super::{
    attached_usage_counts, index_bytes, micromap_build_sizes, micromap_limits, triangle_bytes,
    AttachedMicromap, Micromap, MicromapBuildDesc, MicromapError, MicromapTriangle, OpacityFormat,
    OpacityIndex,
};
use crate::accel::test_scene::{ray_device, ray_request, Scene, Tracer, BUILD, HITS};
use crate::accel::{build_sizes, AccelError, BufferSlice, Geometry, Level, Triangles};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandRecorder, CopyMode};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};
use crate::test_support::{support_for, test_device_with, TestDevice};

pub(super) const TRIANGLES: [MicromapTriangle; 1] = [MicromapTriangle {
    data_offset: 0,
    subdivision_level: 0,
    format: OpacityFormat::TwoState,
}];
const MICROMAP_QUERY: &[u8] = include_bytes!("../test_shaders/micromap_query.comp.spv");
const TRANSPARENT: u8 = 0;
pub(super) const OPAQUE: u8 = 1;
const MISSES: [u32; 4] = [0; 4];
/// Where each input starts past the first 256-byte aligned address.
pub(super) const TRIANGLE_ARRAY_OFFSET: u64 = 256;
const INDEX_OFFSET: u64 = 512;
pub(super) const INPUTS_SIZE: u64 = 1024;
pub(super) type Flags = vk::BuildMicromapFlagsEXT;

pub(super) fn micromap_device(name: &'static str) -> Option<TestDevice> {
    support_for(name, &[ash::ext::opacity_micromap::NAME], &["micromap"])?;
    test_device_with(name, &micromap_request())
}

/// The scene's request plus micromaps.
pub(super) fn micromap_request() -> DeviceRequest {
    let mut request = ray_request();
    request.extensions.push(ash::ext::opacity_micromap::NAME);
    request
        .features
        .enable::<vk::PhysicalDeviceOpacityMicromapFeaturesEXT>(|f| f.micromap(true));
    request
}

/// The opacity data, packed triangles and indices, each on 256 bytes.
pub(super) struct Inputs {
    buffer: Arc<Buffer>,
    start: u64,
}

impl Inputs {
    pub(super) fn new(scene: &Scene, state: u8, indices: &[OpacityIndex]) -> Self {
        let desc = BufferDesc {
            name: "micromap inputs",
            size: INPUTS_SIZE,
            usage: vk::BufferUsageFlags::MICROMAP_BUILD_INPUT_READ_ONLY_EXT
                | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            memory: MemoryUsage::Upload,
            lifetime: Lifetime::General,
            priority: None,
        };
        let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
        let address = buffer.device_address().unwrap();
        let start = address.next_multiple_of(256) - address;
        let mut map = buffer.map().unwrap();
        map.write(start, &[state]).unwrap();
        map.write(start + TRIANGLE_ARRAY_OFFSET, &triangle_bytes(&TRIANGLES))
            .unwrap();
        map.write(start + INDEX_OFFSET, &index_bytes(indices).unwrap())
            .unwrap();
        drop(map);
        Self { buffer, start }
    }

    pub(super) fn at(&self, offset: u64) -> BufferSlice<'_> {
        BufferSlice {
            buffer: &self.buffer,
            offset: self.start + offset,
        }
    }

    /// The buffer that holds them all.
    pub(super) fn buffer(&self) -> &Arc<Buffer> {
        &self.buffer
    }

    pub(super) fn build<'a>(
        &'a self,
        scene: &'a Scene,
        destination: &'a Arc<Micromap>,
        flags: Flags,
    ) -> MicromapBuildDesc<'a> {
        MicromapBuildDesc {
            destination,
            flags,
            triangles: &TRIANGLES,
            data: self.at(0),
            triangle_array: self.at(TRIANGLE_ARRAY_OFFSET),
            scratch: BufferSlice::whole(&scene.scratch),
        }
    }
}

/// A micromap sized for the triangle and built from `inputs`.
pub(super) fn build_micromap(scene: &Scene, inputs: &Inputs, flags: Flags) -> Arc<Micromap> {
    let device = scene.allocator.device();
    let sizes = micromap_build_sizes(device, &TRIANGLES, flags).unwrap();
    let micromap = Micromap::new(&scene.allocator, "micromap", sizes.micromap).unwrap();
    scene.run(|recorder| {
        // SAFETY: the inputs were written before submission.
        unsafe { recorder.build_micromap(&inputs.build(scene, &micromap, flags)) }.unwrap();
    });
    micromap
}

/// The scene's triangle with `attached`.
pub(super) fn attached_triangle<'a>(
    scene: &'a Scene,
    attached: AttachedMicromap<'a>,
) -> Geometry<'a> {
    Geometry::Triangles(Triangles {
        micromap: Some(attached),
        ..scene.triangles()
    })
}

/// What the four rays hit through the scene's triangle with `attached`.
fn trace_attached(test: &TestDevice, scene: &Scene, attached: AttachedMicromap<'_>) -> [u32; 4] {
    let (bottom, top) = scene.build_geometry(BUILD, attached_triangle(scene, attached));
    let tracer = Tracer::with_shader(test, scene, &top, MICROMAP_QUERY).unwrap();
    scene.run(|recorder| {
        // SAFETY: the structures were built by the last submission, which
        // the host waited for.
        unsafe { tracer.trace(recorder, &scene.hits) };
    });
    let hits = scene.hits();
    drop((tracer, top, bottom));
    hits
}

#[test]
#[ignore = "needs a Vulkan device"]
fn micromap_states_decide_what_rays_hit() {
    let Some(test) = micromap_device("micromap_states_decide_what_rays_hit") else {
        return;
    };
    let scene = Scene::new(&test);
    let own = attached_usage_counts(&[OpacityIndex::Triangle(0)], &TRIANGLES).unwrap();
    let cases: [(u8, Option<OpacityIndex>, [u32; 4]); 4] = [
        (TRANSPARENT, None, MISSES),
        (TRANSPARENT, Some(OpacityIndex::Triangle(0)), MISSES),
        (OPAQUE, None, HITS),
        (OPAQUE, Some(OpacityIndex::FullyTransparent), MISSES),
    ];
    let mut results = Vec::new();
    for (state, index, _) in cases {
        let indices: Vec<OpacityIndex> = index.into_iter().collect();
        let inputs = Inputs::new(&scene, state, &indices);
        let micromap = build_micromap(&scene, &inputs, Flags::PREFER_FAST_TRACE);
        let counts = match index {
            Some(index) => attached_usage_counts(&[index], &TRIANGLES).unwrap(),
            None => own.clone(),
        };
        let attached = AttachedMicromap {
            micromap: &micromap,
            indices: index.map(|_| inputs.at(INDEX_OFFSET)),
            base_triangle: 0,
            usage_counts: &counts,
        };
        results.push(trace_attached(&test, &scene, attached));
    }
    let expected: Vec<[u32; 4]> = cases.iter().map(|case| case.2).collect();
    assert_eq!(results, expected);
    drop(scene);
    test.finish();
}

/// Builds `micromap` and writes its compacted and serialized sizes.
fn size_micromap(
    scene: &Scene,
    inputs: &Inputs,
    micromap: &Arc<Micromap>,
    pools: [&Arc<QueryPool>; 2],
) {
    let flags = Flags::PREFER_FAST_TRACE | Flags::ALLOW_COMPACTION;
    scene.run(|recorder: &mut CommandRecorder<'_>| {
        // SAFETY: the inputs were written before submission, and the
        // barrier orders the build before the size queries.
        unsafe {
            for pool in pools {
                recorder.reset_queries(pool, 0, 1).unwrap();
            }
            recorder
                .build_micromap(&inputs.build(scene, micromap, flags))
                .unwrap();
            recorder
                .memory_barrier(&[Access::MicromapWrite], &[Access::MicromapRead])
                .unwrap();
            for pool in pools {
                recorder
                    .write_micromap_properties(&[micromap], pool, 0)
                    .unwrap();
            }
        }
    });
}

/// Also checks that a list keeps what its micromap commands read and write
/// until it is dropped: [`check_a_list_keeps_what_its_commands_use`].
#[test]
#[ignore = "needs a Vulkan device"]
fn compacts_copies_and_sizes_micromaps() {
    let Some(test) = micromap_device("compacts_copies_and_sizes_micromaps") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let flags = Flags::PREFER_FAST_TRACE | Flags::ALLOW_COMPACTION;
    let sizes = micromap_build_sizes(&test.device, &TRIANGLES, flags).unwrap();
    let micromap = Micromap::new(&scene.allocator, "micromap", sizes.micromap).unwrap();
    let pool = |name, kind| QueryPool::new(&test.device, name, kind, 1).unwrap();
    let compacted_pool = pool("compacted", QueryKind::MicromapCompactedSize);
    let serial_pool = pool("serialized", QueryKind::MicromapSerializationSize);
    size_micromap(&scene, &inputs, &micromap, [&compacted_pool, &serial_pool]);
    // SAFETY: the finished submission reset the query first.
    let result = |pool: &QueryPool| unsafe { pool.results(0, 1) }.unwrap()[0].as_ref().unwrap()[0];
    let compacted_size = result(&compacted_pool);
    assert!(compacted_size > 0 && compacted_size <= micromap.size());
    assert!(result(&serial_pool) > 0);
    let compacted = Micromap::new(&scene.allocator, "compacted", compacted_size).unwrap();
    let clone = Micromap::new(&scene.allocator, "clone", micromap.size()).unwrap();
    scene.run(|recorder| {
        // SAFETY: the source was built by the last submission, and the
        // two copies write different micromaps.
        unsafe {
            recorder
                .copy_micromap(&micromap, &compacted, CopyMode::Compact)
                .unwrap();
            recorder
                .copy_micromap(&micromap, &clone, CopyMode::Clone)
                .unwrap();
        }
    });
    drop(micromap);
    let counts = attached_usage_counts(&[OpacityIndex::Triangle(0)], &TRIANGLES).unwrap();
    for copy in [&compacted, &clone] {
        let attached = AttachedMicromap {
            micromap: copy,
            indices: None,
            base_triangle: 0,
            usage_counts: &counts,
        };
        assert_eq!(trace_attached(&test, &scene, attached), HITS);
    }
    check_a_list_keeps_what_its_commands_use(&test, &scene);
    drop((clone, compacted, compacted_pool, serial_pool, inputs, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_micromaps_that_break_the_rules() {
    let Some(test) = micromap_device("refuses_micromaps_that_break_the_rules") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let built = build_micromap(&scene, &inputs, Flags::PREFER_FAST_TRACE);
    let unbuilt = Micromap::new(&scene.allocator, "unbuilt", built.size()).unwrap();
    let limits = micromap_limits(&test.device).unwrap();
    let deep = [MicromapTriangle {
        subdivision_level: u16::try_from(limits.max_two_state_level + 1).unwrap(),
        ..TRIANGLES[0]
    }];
    assert!(matches!(
        micromap_build_sizes(&test.device, &deep, Flags::PREFER_FAST_TRACE),
        Err(VulkanError::Micromap(MicromapError::Limit {
            what: "a two-state triangle's subdivision level",
            ..
        }))
    ));
    let pool = QueryPool::new(
        &test.device,
        "compacted",
        QueryKind::MicromapCompactedSize,
        1,
    )
    .unwrap();
    let invalid = |result: Result<(), VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Micromap(MicromapError::Invalid(_)))
        )
    };
    scene.run(|recorder| {
        let build = inputs.build(&scene, &unbuilt, Flags::PREFER_FAST_TRACE);
        // SAFETY: every command here is refused, so nothing is recorded.
        unsafe {
            let misaligned = MicromapBuildDesc {
                data: inputs.at(1),
                ..build
            };
            assert!(invalid(recorder.build_micromap(&misaligned)));
            let unusable = MicromapBuildDesc {
                data: BufferSlice::whole(&scene.hits),
                ..build
            };
            assert!(invalid(recorder.build_micromap(&unusable)));
            assert!(matches!(
                recorder.build_micromap(&MicromapBuildDesc {
                    triangles: &deep,
                    ..build
                }),
                Err(VulkanError::Micromap(MicromapError::Limit { .. }))
            ));
            let misaligned = MicromapBuildDesc {
                scratch: BufferSlice {
                    buffer: &scene.scratch,
                    offset: 1,
                },
                ..build
            };
            assert!(matches!(
                recorder.build_micromap(&misaligned),
                Err(VulkanError::Accel(AccelError::Unaligned {
                    what: "scratch address",
                    ..
                }))
            ));
            for mode in [CopyMode::Clone, CopyMode::Compact] {
                assert!(matches!(
                    recorder.copy_micromap(&built, &built, mode),
                    Err(VulkanError::Micromap(MicromapError::Invalid(
                        "a copy's source and destination differ"
                    )))
                ));
            }
            assert!(invalid(recorder.copy_micromap(
                &built,
                &unbuilt,
                CopyMode::Compact
            )));
            assert!(invalid(recorder.copy_micromap(
                &unbuilt,
                &built,
                CopyMode::Clone
            )));
            assert!(invalid(recorder.write_micromap_properties(
                &[&built],
                &pool,
                0
            )));
        }
    });
    let counts = attached_usage_counts(&[OpacityIndex::Triangle(0)], &TRIANGLES).unwrap();
    let attached = AttachedMicromap {
        micromap: &unbuilt,
        indices: None,
        base_triangle: 0,
        usage_counts: &counts,
    };
    let geometry = attached_triangle(&scene, attached);
    assert!(matches!(
        build_sizes(&test.device, Level::Bottom, BUILD, &[geometry]),
        Err(VulkanError::Micromap(MicromapError::Invalid(_)))
    ));
    drop((pool, unbuilt, built, inputs, scene));
    test.finish();
}

/// A host-readable buffer of `size` bytes past a 256-byte aligned start,
/// and that start's offset.
fn serial_memory(scene: &Scene, size: u64) -> (Arc<Buffer>, u64) {
    let desc = BufferDesc {
        name: "serialized micromap",
        size: size + 256,
        usage: vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
    let address = buffer.device_address().unwrap();
    (buffer, address.next_multiple_of(256) - address)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn serializes_and_deserializes_a_micromap() {
    let Some(test) = micromap_device("serializes_and_deserializes_a_micromap") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let flags = Flags::PREFER_FAST_TRACE | Flags::ALLOW_COMPACTION;
    let sizes = micromap_build_sizes(&test.device, &TRIANGLES, flags).unwrap();
    let micromap = Micromap::new(&scene.allocator, "micromap", sizes.micromap).unwrap();
    let pool = |name, kind| QueryPool::new(&test.device, name, kind, 1).unwrap();
    let serial_pool = pool("serialized", QueryKind::MicromapSerializationSize);
    let compacted_pool = pool("compacted", QueryKind::MicromapCompactedSize);
    size_micromap(&scene, &inputs, &micromap, [&serial_pool, &compacted_pool]);
    // SAFETY: the finished submission reset the query first.
    let serialized_size = unsafe { serial_pool.results(0, 1) }.unwrap()[0]
        .as_ref()
        .unwrap()[0];
    let (memory, start) = serial_memory(&scene, serialized_size);
    let slice = BufferSlice {
        buffer: &memory,
        offset: start,
    };
    let unbuilt = Micromap::new(&scene.allocator, "unbuilt", micromap.size()).unwrap();
    scene.run(|recorder| {
        // SAFETY: the micromap was built by the last submission, the
        // memory holds its serialized size, and the barrier orders the
        // copy before the host reads it; the refused calls record nothing.
        unsafe {
            let misaligned = BufferSlice {
                offset: start + 1,
                ..slice
            };
            assert!(recorder.serialize_micromap(&micromap, misaligned).is_err());
            assert!(recorder.serialize_micromap(&unbuilt, slice).is_err());
            recorder.serialize_micromap(&micromap, slice).unwrap();
            recorder
                .memory_barrier(&[Access::MicromapSerialWrite], &[Access::HostRead])
                .unwrap();
        }
    });
    let mut version = [0_u8; 32];
    memory.map().unwrap().read(start, &mut version).unwrap();
    assert!(Micromap::is_compatible(&test.device, &version).unwrap());
    let restored = Micromap::new(&scene.allocator, "restored", micromap.size()).unwrap();
    drop(micromap);
    scene.run(|recorder| {
        // SAFETY: the serialization finished in the last submission.
        unsafe { recorder.deserialize_micromap(slice, &restored) }.unwrap();
    });
    let counts = attached_usage_counts(&[OpacityIndex::Triangle(0)], &TRIANGLES).unwrap();
    let attached = AttachedMicromap {
        micromap: &restored,
        indices: None,
        base_triangle: 0,
        usage_counts: &counts,
    };
    assert_eq!(trace_attached(&test, &scene, attached), HITS);
    drop((
        restored,
        unbuilt,
        memory,
        serial_pool,
        compacted_pool,
        inputs,
        scene,
    ));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn micromaps_need_the_extension() {
    let Some(test) = ray_device("micromaps_need_the_extension") else {
        return;
    };
    let scene = Scene::new(&test);
    assert!(matches!(
        Micromap::new(&scene.allocator, "micromap", 256),
        Err(VulkanError::Micromap(MicromapError::NotEnabled))
    ));
    assert!(matches!(
        micromap_build_sizes(&test.device, &TRIANGLES, Flags::empty()),
        Err(VulkanError::Micromap(MicromapError::NotEnabled))
    ));
    drop(scene);
    test.finish();
}
