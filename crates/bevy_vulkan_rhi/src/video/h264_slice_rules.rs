//! Rules for the slices of an encoded H.264 picture: how many there are,
//! their QPs and their types. No Vulkan calls.

use ash::vk;
use vk::VideoEncodeH264CapabilityFlagsKHR as Flags;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::{H264EncodeLimits, H264Slice};
use crate::commands::CommandError;

/// The side of a macroblock.
const MACROBLOCK: u32 = 16;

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
    let one_type = slices
        .iter()
        .all(|slice| slice.header.slice_type == first.header.slice_type);
    if !one_type && !limits.flags.contains(Flags::DIFFERENT_SLICE_TYPE) {
        return Err(CommandError::Invalid(
            "the encoder takes slices of one type per picture",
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
    use ash::vk::native::StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_P as SLICE_P;
    use vk::VideoEncodeH264CapabilityFlagsKHR as Flags;
    use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

    use super::check_h264_slices;
    use crate::commands::CommandError;
    use crate::video::h264_test_sets::intra_slice;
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
    fn slices_share_a_type_unless_the_encoder_takes_several() {
        let intra = intra_slice();
        let mut inter = intra_slice();
        inter.slice_type = SLICE_P;
        let slices = [&intra, &inter].map(|header| H264Slice {
            header,
            constant_qp: 26,
        });
        let check = |flags| check_h264_slices(&slices, EXTENT, Mode::DISABLED, &limits(flags));
        assert!(check(Flags::DIFFERENT_SLICE_TYPE).is_ok());
        assert_eq!(
            reason(check(Flags::empty())),
            "the encoder takes slices of one type per picture"
        );
    }
}
