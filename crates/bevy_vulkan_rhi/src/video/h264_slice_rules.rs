//! Rules for an encoded H.264 picture, which refers to no other picture,
//! and for its slices: how many there are, their QPs and their types. No
//! Vulkan calls.

use ash::vk;
use ash::vk::native::{
    StdVideoEncodeH264PictureInfo, StdVideoEncodeH264ReferenceListsInfo,
    StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_I as PICTURE_I,
    StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_IDR as PICTURE_IDR,
    StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_I as SLICE_I,
};
use vk::VideoEncodeH264CapabilityFlagsKHR as Flags;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::{H264EncodeLimits, H264Slice};
use crate::commands::CommandError;

/// The side of a macroblock.
const MACROBLOCK: u32 = 16;

/// `STD_VIDEO_H264_NO_REFERENCE_PICTURE`, which ash 0.38 doesn't name.
pub(super) const NO_REFERENCE: u8 = 0xFF;

/// Checks `picture`, whose `pRefLists` points to `lists`, needs no
/// reference pictures: encodes are given none.
pub(crate) fn check_h264_picture(
    picture: &StdVideoEncodeH264PictureInfo,
    lists: Option<&StdVideoEncodeH264ReferenceListsInfo>,
) -> Result<(), CommandError> {
    if ![PICTURE_IDR, PICTURE_I].contains(&picture.primary_pic_type) {
        return Err(CommandError::Invalid(
            "encodes have no reference pictures, so the picture is an IDR or I picture",
        ));
    }
    let names_none = lists.is_none_or(|lists| {
        let mut entries = lists.RefPicList0.iter().chain(&lists.RefPicList1);
        entries.all(|&entry| entry == NO_REFERENCE)
    });
    if !names_none {
        return Err(CommandError::Invalid(
            "encodes have no reference pictures, so reference lists name none",
        ));
    }
    Ok(())
}

/// Checks `slices` of a picture of `extent`, encoded in rate control
/// `mode`, against the encoder's `limits`.
pub(crate) fn check_h264_slices(
    slices: &[H264Slice<'_>],
    extent: vk::Extent2D,
    mode: Mode,
    limits: &H264EncodeLimits,
) -> Result<(), CommandError> {
    let Some(first) = slices.first() else {
        return Err(CommandError::Invalid("a picture has at least one slice"));
    };
    check_count(slices.len(), extent, limits)?;
    check_qps(slices, first.constant_qp, mode, limits)?;
    if slices
        .iter()
        .any(|slice| slice.header.slice_type != SLICE_I)
    {
        return Err(CommandError::Invalid(
            "encodes have no reference pictures, so every slice is an I slice",
        ));
    }
    Ok(())
}

fn check_count(
    count: usize,
    extent: vk::Extent2D,
    limits: &H264EncodeLimits,
) -> Result<(), CommandError> {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    if count > limits.max_slice_count {
        return Err(CommandError::OverLimit {
            what: "maxSliceCount",
            value: count,
            max: limits.max_slice_count,
        });
    }
    let rows = extent.height.div_ceil(MACROBLOCK);
    if limits.flags.contains(Flags::ROW_UNALIGNED_SLICE) {
        let blocks = extent.width.div_ceil(MACROBLOCK).saturating_mul(rows);
        if count > blocks {
            return Err(CommandError::Invalid(
                "a picture has no more slices than macroblocks",
            ));
        }
    } else if count > rows {
        return Err(CommandError::Invalid(
            "the encoder takes no more slices than macroblock rows",
        ));
    }
    Ok(())
}

fn check_qps(
    slices: &[H264Slice<'_>],
    first_qp: i32,
    mode: Mode,
    limits: &H264EncodeLimits,
) -> Result<(), CommandError> {
    let all = |allowed: &dyn Fn(i32) -> bool| slices.iter().all(|slice| allowed(slice.constant_qp));
    if mode != Mode::DISABLED {
        return if all(&|qp| qp == 0) {
            Ok(())
        } else {
            Err(CommandError::Invalid(
                "slice QPs are 0 unless rate control is disabled",
            ))
        };
    }
    if !all(&|qp| (limits.min_qp..=limits.max_qp).contains(&qp)) {
        return Err(CommandError::Invalid(
            "with rate control disabled, slice QPs are from minQp to maxQp",
        ));
    }
    if !limits.flags.contains(Flags::PER_SLICE_CONSTANT_QP) && !all(&|qp| qp == first_qp) {
        return Err(CommandError::Invalid(
            "the encoder takes one QP for all of a picture's slices",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use ash::vk::native::{
        StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_I as PICTURE_I,
        StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_IDR as PICTURE_IDR,
        StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_P as PICTURE_P,
        StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_P as SLICE_P,
    };
    use vk::VideoEncodeH264CapabilityFlagsKHR as Flags;
    use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

    use super::{check_h264_picture, check_h264_slices};
    use crate::commands::CommandError;
    use crate::video::h264_test_sets::{idr_picture, intra_slice, no_references};
    use crate::video::{H264EncodeLimits, H264Slice};

    /// Three macroblocks by two, the last of each partly covered.
    const EXTENT: vk::Extent2D = vk::Extent2D {
        width: 40,
        height: 24,
    };

    fn limits(flags: Flags) -> H264EncodeLimits {
        H264EncodeLimits {
            flags,
            max_slice_count: 8,
            min_qp: 10,
            max_qp: 40,
            requires_gop_remaining_frames: false,
        }
    }

    /// Checks one slice for each of `qps`.
    fn check(flags: Flags, mode: Mode, qps: &[i32]) -> Result<(), CommandError> {
        let header = intra_slice();
        let slices: Vec<_> = qps
            .iter()
            .map(|&constant_qp| H264Slice {
                header: &header,
                constant_qp,
            })
            .collect();
        check_h264_slices(&slices, EXTENT, mode, &limits(flags))
    }

    fn reason(result: Result<(), CommandError>) -> &'static str {
        match result {
            Err(CommandError::Invalid(reason)) => reason,
            other => panic!("refused: {other:?}"),
        }
    }

    #[test]
    fn slices_fit_the_encoder_and_the_picture() {
        let unaligned = Flags::ROW_UNALIGNED_SLICE;
        assert!(check(Flags::empty(), Mode::DISABLED, &[26; 2]).is_ok());
        assert!(check(unaligned, Mode::DISABLED, &[26; 6]).is_ok());
        assert_eq!(
            reason(check(unaligned, Mode::DISABLED, &[])),
            "a picture has at least one slice"
        );
        assert_eq!(
            reason(check(Flags::empty(), Mode::DISABLED, &[26; 3])),
            "the encoder takes no more slices than macroblock rows"
        );
        assert_eq!(
            reason(check(unaligned, Mode::DISABLED, &[26; 7])),
            "a picture has no more slices than macroblocks"
        );
        assert!(matches!(
            check(unaligned, Mode::DISABLED, &[26; 9]),
            Err(CommandError::OverLimit {
                what: "maxSliceCount",
                value: 9,
                max: 8
            })
        ));
    }

    #[test]
    fn qps_suit_the_rate_control() {
        for qp in [10, 40] {
            assert!(check(Flags::empty(), Mode::DISABLED, &[qp]).is_ok());
        }
        for qp in [9, 41] {
            assert_eq!(
                reason(check(Flags::empty(), Mode::DISABLED, &[qp])),
                "with rate control disabled, slice QPs are from minQp to maxQp"
            );
        }
        for mode in [Mode::DEFAULT, Mode::CBR, Mode::VBR] {
            assert!(check(Flags::empty(), mode, &[0]).is_ok());
            assert_eq!(
                reason(check(Flags::empty(), mode, &[26])),
                "slice QPs are 0 unless rate control is disabled"
            );
        }
    }

    #[test]
    fn slices_share_a_qp_unless_the_encoder_takes_several() {
        let per_slice = Flags::PER_SLICE_CONSTANT_QP;
        assert!(check(per_slice, Mode::DISABLED, &[20, 30]).is_ok());
        assert_eq!(
            reason(check(Flags::empty(), Mode::DISABLED, &[20, 30])),
            "the encoder takes one QP for all of a picture's slices"
        );
    }

    #[test]
    fn slices_are_intra_coded() {
        let intra = intra_slice();
        let mut inter = intra_slice();
        inter.slice_type = SLICE_P;
        for headers in [[&inter, &inter], [&intra, &inter]] {
            let slices = headers.map(|header| H264Slice {
                header,
                constant_qp: 26,
            });
            let limits = limits(Flags::DIFFERENT_SLICE_TYPE);
            assert_eq!(
                reason(check_h264_slices(&slices, EXTENT, Mode::DISABLED, &limits)),
                "encodes have no reference pictures, so every slice is an I slice"
            );
        }
    }

    #[test]
    fn pictures_are_intra_coded() {
        let mut picture = idr_picture(true);
        for kind in [PICTURE_IDR, PICTURE_I] {
            picture.primary_pic_type = kind;
            assert!(check_h264_picture(&picture, None).is_ok());
        }
        picture.primary_pic_type = PICTURE_P;
        assert_eq!(
            reason(check_h264_picture(&picture, None)),
            "encodes have no reference pictures, so the picture is an IDR or I picture"
        );
    }

    #[test]
    fn reference_lists_name_no_picture() {
        let picture = idr_picture(true);
        let empty = no_references();
        assert!(check_h264_picture(&picture, Some(&empty)).is_ok());
        let mut first = empty;
        first.RefPicList0[31] = 0;
        let mut second = empty;
        second.RefPicList1[0] = 0;
        for lists in [first, second] {
            assert_eq!(
                reason(check_h264_picture(&picture, Some(&lists))),
                "encodes have no reference pictures, so reference lists name none"
            );
        }
    }
}
