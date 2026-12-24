//! Unit tests for opacity micromap accesses.

use ash::vk;

use super::*;

const MICROMAP_BUILD: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::MICROMAP_BUILD_EXT;

#[test]
fn a_micromap_build_reads_its_inputs_as_shader_reads() {
    let masks = memory_masks(&[Access::HostWrite], &[Access::MicromapInput])
        .unwrap()
        .unwrap();
    assert_eq!(masks.dst_stage, MICROMAP_BUILD);
    assert_eq!(masks.dst_access, vk::AccessFlags2::SHADER_READ);
}

#[test]
fn a_copy_after_a_micromap_build_sees_its_writes() {
    let masks = memory_masks(&[Access::MicromapWrite], &[Access::MicromapRead])
        .unwrap()
        .unwrap();
    assert_eq!(masks.src_stage, MICROMAP_BUILD);
    assert!(masks
        .src_access
        .contains(vk::AccessFlags2::MICROMAP_WRITE_EXT));
    assert_eq!(masks.dst_stage, MICROMAP_BUILD);
    assert_eq!(masks.dst_access, vk::AccessFlags2::MICROMAP_READ_EXT);
}

#[test]
fn a_structure_build_reads_an_attached_micromap() {
    let masks = memory_masks(&[Access::MicromapWrite], &[Access::MicromapAttached])
        .unwrap()
        .unwrap();
    assert_eq!(
        masks.dst_stage,
        vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR
    );
    assert_eq!(masks.dst_access, vk::AccessFlags2::MICROMAP_READ_EXT);
}

#[test]
fn deserializing_reads_what_serializing_wrote_as_transfers() {
    let masks = memory_masks(
        &[Access::MicromapSerialWrite],
        &[Access::MicromapSerialRead],
    )
    .unwrap()
    .unwrap();
    assert_eq!(masks.src_stage, MICROMAP_BUILD);
    assert_eq!(masks.src_access, vk::AccessFlags2::TRANSFER_WRITE);
    assert_eq!(masks.dst_stage, MICROMAP_BUILD);
    assert_eq!(masks.dst_access, vk::AccessFlags2::TRANSFER_READ);
}
