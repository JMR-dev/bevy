//! H.264 parameter sets, picture and slice parameters for the device
//! tests: one 4:2:0, 8-bit, progressive IDR picture of a given size.

use ash::vk::native::{
    StdVideoDecodeH264PictureInfo, StdVideoDecodeH264ReferenceInfo, StdVideoEncodeH264PictureInfo,
    StdVideoEncodeH264ReferenceInfo, StdVideoEncodeH264ReferenceListsInfo,
    StdVideoEncodeH264SliceHeader,
    StdVideoH264ChromaFormatIdc_STD_VIDEO_H264_CHROMA_FORMAT_IDC_420 as CHROMA_420,
    StdVideoH264LevelIdc_STD_VIDEO_H264_LEVEL_IDC_4_1 as LEVEL_4_1,
    StdVideoH264PictureParameterSet,
    StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_IDR as PICTURE_IDR,
    StdVideoH264PocType_STD_VIDEO_H264_POC_TYPE_0 as POC_TYPE_0,
    StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH as HIGH,
    StdVideoH264SequenceParameterSet, StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_I as SLICE_I,
};

use super::h264_slice_rules::NO_REFERENCE;

/// A zeroed std-video struct.
///
/// # Safety
///
/// `T` is one of the plain C structs of the std-video headers, for which
/// all zero bytes are valid: integers, enums, bitfields and null pointers.
unsafe fn zeroed<T>() -> T {
    // SAFETY: the caller vouches all-zero is a valid `T`.
    unsafe { core::mem::zeroed() }
}

/// A sequence parameter set for `width` × `height` pictures, both whole
/// macroblocks: High profile, level 4.1, POC type 0, frames only.
pub(crate) fn sps(width: u32, height: u32) -> StdVideoH264SequenceParameterSet {
    // SAFETY: a std-video struct.
    let mut sps: StdVideoH264SequenceParameterSet = unsafe { zeroed() };
    sps.flags.set_frame_mbs_only_flag(1);
    sps.flags.set_direct_8x8_inference_flag(1);
    sps.profile_idc = HIGH;
    sps.level_idc = LEVEL_4_1;
    sps.chroma_format_idc = CHROMA_420;
    sps.pic_order_cnt_type = POC_TYPE_0;
    sps.log2_max_pic_order_cnt_lsb_minus4 = 4;
    sps.max_num_ref_frames = 1;
    sps.pic_width_in_mbs_minus1 = width / 16 - 1;
    sps.pic_height_in_map_units_minus1 = height / 16 - 1;
    sps
}

/// A picture parameter set for [`sps`], with CAVLC and deblocking control.
pub(crate) fn pps() -> StdVideoH264PictureParameterSet {
    // SAFETY: a std-video struct.
    let mut pps: StdVideoH264PictureParameterSet = unsafe { zeroed() };
    pps.flags.set_deblocking_filter_control_present_flag(1);
    pps
}

/// The picture parameters of an IDR picture, kept as a reference picture
/// when `reference` is set.
pub(crate) fn idr_picture(reference: bool) -> StdVideoEncodeH264PictureInfo {
    // SAFETY: a std-video struct.
    let mut picture: StdVideoEncodeH264PictureInfo = unsafe { zeroed() };
    picture.flags.set_IdrPicFlag(1);
    picture.flags.set_is_reference(reference.into());
    picture.primary_pic_type = PICTURE_IDR;
    picture
}

/// The reference information of the IDR picture [`idr_picture`] keeps:
/// frame number and order count 0.
pub(crate) fn idr_encode_reference() -> StdVideoEncodeH264ReferenceInfo {
    // SAFETY: a std-video struct.
    let mut reference: StdVideoEncodeH264ReferenceInfo = unsafe { zeroed() };
    reference.primary_pic_type = PICTURE_IDR;
    reference
}

/// Reference lists that name no picture.
pub(crate) fn no_references() -> StdVideoEncodeH264ReferenceListsInfo {
    // SAFETY: a std-video struct.
    let mut lists: StdVideoEncodeH264ReferenceListsInfo = unsafe { zeroed() };
    lists.RefPicList0 = [NO_REFERENCE; 32];
    lists.RefPicList1 = [NO_REFERENCE; 32];
    lists
}

/// The header of an I slice covering the whole picture.
pub(crate) fn intra_slice() -> StdVideoEncodeH264SliceHeader {
    // SAFETY: a std-video struct.
    let mut header: StdVideoEncodeH264SliceHeader = unsafe { zeroed() };
    header.slice_type = SLICE_I;
    header
}

/// The decode parameters of the picture [`idr_picture`] encodes: an IDR,
/// intra picture with frame number, IDR id and order count 0, a reference
/// picture when `reference` is set.
pub(crate) fn idr_decode_picture(reference: bool) -> StdVideoDecodeH264PictureInfo {
    // SAFETY: a std-video struct.
    let mut picture: StdVideoDecodeH264PictureInfo = unsafe { zeroed() };
    picture.flags.set_IdrPicFlag(1);
    picture.flags.set_is_intra(1);
    picture.flags.set_is_reference(reference.into());
    picture
}

/// The reference information of a decoded IDR picture: frame number and
/// order counts 0.
pub(crate) fn idr_decode_reference() -> StdVideoDecodeH264ReferenceInfo {
    // SAFETY: a std-video struct.
    unsafe { zeroed() }
}
