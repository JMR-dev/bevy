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

#[test]
fn decoding_reads_its_bitstream_and_writes_its_output() {
    let output = Access::VideoDecodeDst.info();
    assert_eq!(output.stage, vk::PipelineStageFlags2::VIDEO_DECODE_KHR);
    assert_eq!(output.access, vk::AccessFlags2::VIDEO_DECODE_WRITE_KHR);
    assert_eq!(output.layout, vk::ImageLayout::VIDEO_DECODE_DST_KHR);
    assert!(output.writes);
    let masks = memory_masks(&[Access::HostWrite], &[Access::VideoDecodeBitstream])
        .unwrap()
        .unwrap();
    assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::VIDEO_DECODE_KHR);
    assert_eq!(masks.dst_access, vk::AccessFlags2::VIDEO_DECODE_READ_KHR);
    assert!(!Access::VideoDecodeBitstream.info().writes);
}

#[test]
fn encoding_reads_its_source_and_writes_its_bitstream() {
    let source = Access::VideoEncodeSrc.info();
    assert_eq!(source.stage, vk::PipelineStageFlags2::VIDEO_ENCODE_KHR);
    assert_eq!(source.access, vk::AccessFlags2::VIDEO_ENCODE_READ_KHR);
    assert_eq!(source.layout, vk::ImageLayout::VIDEO_ENCODE_SRC_KHR);
    assert!(!source.writes);
    let masks = memory_masks(&[Access::VideoEncodeBitstream], &[Access::HostRead])
        .unwrap()
        .unwrap();
    assert_eq!(masks.src_stage, vk::PipelineStageFlags2::VIDEO_ENCODE_KHR);
    assert_eq!(masks.src_access, vk::AccessFlags2::VIDEO_ENCODE_WRITE_KHR);
}
