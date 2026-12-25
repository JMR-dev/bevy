//! Device tests for serialization: a bottom level written to memory, its
//! header read on the host, and the copy deserialized and traced.

use alloc::sync::Arc;

use ash::vk;

use super::test_scene::{ray_device, Scene, Tracer, BUILD, HITS};
use super::{
    AccelError, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Level, SerializedHeader,
    SERIAL_ALIGNMENT,
};
use crate::barrier::Access;
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::CopyMode;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryUsage};
use crate::query::{QueryKind, QueryPool};

/// A host-readable buffer for `size` serialized bytes, with room to start
/// them on an aligned address.
pub(super) fn serial_buffer(scene: &Scene, size: u64) -> (Arc<Buffer>, u64) {
    let desc = BufferDesc {
        name: "serialized",
        size: size + SERIAL_ALIGNMENT,
        usage: vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        memory: MemoryUsage::Readback,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
    let address = buffer.device_address().unwrap();
    let offset = address.next_multiple_of(SERIAL_ALIGNMENT) - address;
    (buffer, offset)
}

/// Builds `bottom` and returns its serialized size.
fn build_and_measure(scene: &Scene, bottom: &Arc<AccelerationStructure>) -> u64 {
    let triangle = [scene.triangle()];
    scene.run(|recorder| {
        // SAFETY: the vertices were written before submission.
        unsafe {
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: bottom,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &triangle,
                    scratch: BufferSlice::whole(&scene.scratch),
                    bottom_levels: &[],
                })
                .unwrap();
        }
    });
    serialized_size(scene, bottom)
}

/// The serialized size of `structure`, which an earlier submission built.
pub(super) fn serialized_size(scene: &Scene, structure: &Arc<AccelerationStructure>) -> u64 {
    let device = scene.allocator.device();
    let kind = QueryKind::AccelerationStructureSerializationSize;
    let pool = QueryPool::new(device, "serialized size", kind, 1).unwrap();
    scene.run(|recorder| {
        // SAFETY: the host waited for the submission that built the
        // structure.
        unsafe {
            recorder.reset_queries(&pool, 0, 1).unwrap();
            recorder
                .write_acceleration_structure_properties(&[structure], &pool, 0)
                .unwrap();
        }
    });
    // SAFETY: the finished submission reset the query first.
    unsafe { pool.results(0, 1) }.unwrap()[0].as_ref().unwrap()[0]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn serializes_and_deserializes_a_bottom_level() {
    let Some(test) = ray_device("serializes_and_deserializes_a_bottom_level") else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let size = build_and_measure(&scene, &bottom);
    let (memory, offset) = serial_buffer(&scene, size);
    let slice = BufferSlice {
        buffer: &memory,
        offset,
    };
    scene.run(|recorder| {
        // SAFETY: the bottom level was built by the last submission, and
        // the memory holds the size the query reported.
        unsafe {
            recorder
                .serialize_acceleration_structure(&bottom, slice)
                .unwrap();
        }
        recorder
            .buffer_barrier(
                &memory,
                &[Access::AccelerationStructureSerialWrite],
                &[Access::HostRead],
            )
            .unwrap();
    });
    let mut bytes = vec![0_u8; usize::try_from(size).unwrap()];
    memory.map().unwrap().read(offset, &mut bytes).unwrap();
    let header = SerializedHeader::parse(&bytes).unwrap();
    assert_eq!(header.serialized_size, size);
    assert_eq!(header.bottom_level_count, 0);
    assert!(AccelerationStructure::is_compatible(&test.device, &header).unwrap());
    let restored = AccelerationStructure::new(
        &scene.allocator,
        "restored",
        Level::Bottom,
        header.deserialized_size,
    )
    .unwrap();
    scene.place(&restored, 0.0);
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let tracer = Tracer::new(&test, &scene, &top);
    let instances = [scene.instance_geometry()];
    scene.run(|recorder| {
        // SAFETY: the serialized memory is compatible and was written by
        // the last submission; the barriers order the deserialize, the top
        // level's build and the rays.
        unsafe {
            recorder
                .memory_barrier(
                    &[Access::AccelerationStructureSerialWrite],
                    &[Access::AccelerationStructureSerialRead],
                )
                .unwrap();
            recorder
                .deserialize_acceleration_structure(slice, &restored, &[])
                .unwrap();
            // How the original was built is unknown, so it can't be
            // compacted.
            assert!(matches!(
                recorder.copy_acceleration_structure(&restored, &bottom, CopyMode::Compact),
                Err(VulkanError::Accel(_))
            ));
            recorder
                .memory_barrier(
                    &[Access::AccelerationStructureWrite],
                    &[Access::AccelerationStructureWrite],
                )
                .unwrap();
            recorder
                .build_acceleration_structure(&BuildDesc {
                    destination: &top,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &instances,
                    scratch: BufferSlice::whole(&scene.scratch),
                    bottom_levels: &[&restored],
                })
                .unwrap();
            tracer.trace(recorder, &scene.hits);
        }
    });
    assert_eq!(scene.hits(), HITS);
    drop((tracer, top, restored, bottom, memory, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_serialization_that_breaks_the_rules() {
    let Some(test) = ray_device("refuses_serialization_that_breaks_the_rules") else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let unbuilt = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let size = build_and_measure(&scene, &bottom);
    let (memory, offset) = serial_buffer(&scene, size);
    let aligned = BufferSlice {
        buffer: &memory,
        offset,
    };
    let misaligned = BufferSlice {
        buffer: &memory,
        offset: offset + 8,
    };
    scene.run(|recorder| {
        // SAFETY: every command here is refused, so nothing is recorded.
        unsafe {
            assert!(matches!(
                recorder.serialize_acceleration_structure(&unbuilt, aligned),
                Err(VulkanError::Accel(AccelError::Invalid(_)))
            ));
            assert!(matches!(
                recorder.serialize_acceleration_structure(&bottom, misaligned),
                Err(VulkanError::Accel(AccelError::Unaligned { .. }))
            ));
            assert!(matches!(
                recorder.deserialize_acceleration_structure(aligned, &unbuilt, &[&bottom]),
                Err(VulkanError::Accel(AccelError::Invalid(_)))
            ));
        }
    });
    drop((unbuilt, bottom, memory, scene));
    test.finish();
}
