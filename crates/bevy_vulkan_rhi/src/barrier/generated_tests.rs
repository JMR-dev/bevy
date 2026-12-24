//! Unit tests for device-generated command accesses.

use ash::vk;

use super::*;

const PREPROCESS: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::COMMAND_PREPROCESS_NV;

#[test]
fn preprocessing_reads_what_the_host_wrote() {
    let masks = memory_masks(&[Access::HostWrite], &[Access::CommandPreprocessRead])
        .unwrap()
        .unwrap();
    assert_eq!(masks.dst_stage, PREPROCESS);
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::COMMAND_PREPROCESS_READ_NV
    );
}

#[test]
fn execution_reads_what_preprocessing_wrote_as_indirect_commands() {
    let masks = memory_masks(&[Access::CommandPreprocessWrite], &[Access::IndirectBuffer])
        .unwrap()
        .unwrap();
    assert_eq!(masks.src_stage, PREPROCESS);
    assert_eq!(
        masks.src_access,
        vk::AccessFlags2::COMMAND_PREPROCESS_WRITE_NV
    );
    assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::DRAW_INDIRECT);
}
