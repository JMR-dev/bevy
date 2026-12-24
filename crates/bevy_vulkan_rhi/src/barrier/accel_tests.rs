//! Unit tests for acceleration structure accesses.

use ash::vk;

use super::*;

const BUILD: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR;

#[test]
fn a_build_reads_its_inputs_as_shader_reads() {
    let masks = memory_masks(&[Access::HostWrite], &[Access::AccelerationStructureInput])
        .unwrap()
        .unwrap();
    assert_eq!(masks.dst_stage, BUILD);
    assert_eq!(masks.dst_access, vk::AccessFlags2::SHADER_READ);
}

#[test]
fn a_build_after_a_build_sees_its_writes() {
    let masks = memory_masks(
        &[Access::AccelerationStructureWrite],
        &[Access::AccelerationStructureRead],
    )
    .unwrap()
    .unwrap();
    assert_eq!(masks.src_stage, BUILD);
    assert!(masks
        .src_access
        .contains(vk::AccessFlags2::ACCELERATION_STRUCTURE_WRITE_KHR));
    assert_eq!(masks.dst_stage, BUILD);
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::ACCELERATION_STRUCTURE_READ_KHR
    );
}

#[test]
fn a_shader_traces_through_a_built_structure() {
    let masks = memory_masks(
        &[Access::AccelerationStructureWrite],
        &[Access::AccelerationStructureTrace(Shader::Compute)],
    )
    .unwrap()
    .unwrap();
    assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::COMPUTE_SHADER);
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::ACCELERATION_STRUCTURE_READ_KHR
    );
}

#[test]
fn serialized_memory_moves_as_transfers_in_the_build_stage() {
    let write = Access::AccelerationStructureSerialWrite.info();
    assert_eq!(write.stage, BUILD);
    assert_eq!(write.access, vk::AccessFlags2::TRANSFER_WRITE);
    assert!(write.writes);
    let read = Access::AccelerationStructureSerialRead.info();
    assert_eq!(read.stage, BUILD);
    assert_eq!(read.access, vk::AccessFlags2::TRANSFER_READ);
    assert!(!read.writes);
}

#[test]
fn ray_tracing_shaders_run_in_their_own_stage() {
    let rays = vk::PipelineStageFlags2::RAY_TRACING_SHADER_KHR;
    let write = Access::ShaderStorageWrite(Shader::RayTracing).info();
    assert_eq!(write.stage, rays);
    let table = Access::ShaderBindingTableRead.info();
    assert_eq!(table.stage, rays);
    assert_eq!(table.access, vk::AccessFlags2::SHADER_READ);
    assert!(!table.writes);
}

#[test]
fn reusing_scratch_waits_for_the_last_build() {
    let write = Access::AccelerationStructureWrite.info();
    assert!(write.writes);
    assert!(write
        .access
        .contains(vk::AccessFlags2::ACCELERATION_STRUCTURE_READ_KHR));
}
