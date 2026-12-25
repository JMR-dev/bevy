//! Unit tests for optical flow accesses.

use ash::vk;

use super::*;

const FLOW: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::OPTICAL_FLOW_NV;

#[test]
fn optical_flow_reads_its_inputs_in_general_layout() {
    let info = Access::OpticalFlowRead.info();
    assert_eq!(info.stage, FLOW);
    assert_eq!(info.access, vk::AccessFlags2::OPTICAL_FLOW_READ_NV);
    assert_eq!(info.layout, vk::ImageLayout::GENERAL);
    assert!(!info.writes);
}

#[test]
fn a_copy_after_optical_flow_sees_its_writes() {
    let masks = memory_masks(&[Access::OpticalFlowWrite], &[Access::TransferRead])
        .unwrap()
        .unwrap();
    assert_eq!(masks.src_stage, FLOW);
    assert_eq!(masks.src_access, vk::AccessFlags2::OPTICAL_FLOW_WRITE_NV);
}
