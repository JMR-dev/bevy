//! Device tests for reading encoded H.264 parameter sets back: a picture
//! parameter set alone comes from the sequence parameter set it belongs
//! to, and sets the parameters don't hold are refused.

use alloc::vec::Vec;

use super::encode_test_support::{encode_device, encode_fixture, nal_types, Frame, SIDE};
use super::h264_test_sets::{pps, sps};
use super::{VideoParameterSets, VideoSessionParameters};
use crate::commands::CommandError;
use crate::error::VulkanError;

fn assert_refused(result: Result<Vec<u8>, VulkanError>, reason: &str) {
    assert!(
        matches!(
            result,
            Err(VulkanError::Command(CommandError::Invalid(found))) if found == reason
        ),
        "{result:02x?}"
    );
}

#[test]
#[ignore = "needs a Vulkan device"]
fn reads_a_pps_of_a_nonzero_sps_alone() {
    let Some(test) = encode_device("reads_a_pps_of_a_nonzero_sps_alone") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let mut sps = sps(SIDE, SIDE);
    sps.seq_parameter_set_id = 1;
    let mut pps = pps();
    pps.seq_parameter_set_id = 1;
    let sets = VideoParameterSets::H264 {
        max_sps: 1,
        max_pps: 1,
        sps: &[sps],
        pps: &[pps],
    };
    // SAFETY: the sets' pointers are null, and no flag calls for them.
    let parameters =
        unsafe { VideoSessionParameters::new(&frame.session, "sps 1", &sets, None) }.unwrap();
    let alone = parameters.encoded_h264(None, Some(0)).unwrap();
    assert_eq!(nal_types(&alone), [8], "{alone:02x?}");
    let both = parameters.encoded_h264(Some(1), Some(0)).unwrap();
    assert_eq!(nal_types(&both), [7, 8], "{both:02x?}");

    assert_refused(
        parameters.encoded_h264(Some(9), None),
        "the parameters hold the SPS",
    );
    assert_refused(
        parameters.encoded_h264(None, Some(9)),
        "the parameters hold the PPS, for the SPS if one is named",
    );
    drop((parameters, frame, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn parameters_refuse_sets_with_repeated_ids() {
    let Some(test) = encode_device("parameters_refuse_sets_with_repeated_ids") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let (sps, pps) = (sps(SIDE, SIDE), pps());
    let two_sps = (&[sps, sps][..], &[pps][..]);
    let two_pps = (&[sps][..], &[pps, pps][..]);
    for ((sps, pps), reason) in [
        (two_sps, "no two SPSs have the same ID"),
        (two_pps, "no two PPSs of one SPS have the same ID"),
    ] {
        let sets = VideoParameterSets::H264 {
            max_sps: 2,
            max_pps: 2,
            sps,
            pps,
        };
        // SAFETY: the sets' pointers are null, and no flag calls for them.
        let made = unsafe { VideoSessionParameters::new(&frame.session, "repeated", &sets, None) };
        assert!(
            matches!(
                made,
                Err(VulkanError::Command(CommandError::Invalid(found))) if found == reason
            ),
            "{made:?}"
        );
    }
    drop((frame, fixture));
    test.finish();
}
