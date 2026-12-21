//! Unit tests for video DPB accesses.

use ash::vk;

use super::*;

#[test]
fn dpb_pictures_are_read_and_written_in_their_layouts() {
    let cases = [
        (
            Access::VideoDecodeDpb,
            vk::PipelineStageFlags2::VIDEO_DECODE_KHR,
            vk::AccessFlags2::VIDEO_DECODE_READ_KHR | vk::AccessFlags2::VIDEO_DECODE_WRITE_KHR,
            vk::ImageLayout::VIDEO_DECODE_DPB_KHR,
        ),
        (
            Access::VideoEncodeDpb,
            vk::PipelineStageFlags2::VIDEO_ENCODE_KHR,
            vk::AccessFlags2::VIDEO_ENCODE_READ_KHR | vk::AccessFlags2::VIDEO_ENCODE_WRITE_KHR,
            vk::ImageLayout::VIDEO_ENCODE_DPB_KHR,
        ),
    ];
    for (access, stage, mask, layout) in cases {
        let info = access.info();
        assert_eq!(
            (info.stage, info.access, info.layout),
            (stage, mask, layout)
        );
        assert!(info.writes, "{access:?}");
    }
}
