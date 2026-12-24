//! Unit tests for transform feedback's buffer, counter, draw and stream
//! rules.

use super::feedback_rules::{
    check_byte_count_draw, check_feedback_buffers, check_slots, check_stream, FeedbackLimits,
    FeedbackRange,
};
use super::CommandError;

const LIMITS: FeedbackLimits = FeedbackLimits {
    max_buffers: 4,
    max_buffer_size: 1024,
    max_data_stride: 512,
    max_streams: 4,
    draw: true,
};

fn range(offset: u64, size: Option<u64>, buffer_size: u64) -> FeedbackRange {
    FeedbackRange {
        offset,
        size,
        buffer_size,
    }
}

#[test]
fn feedback_buffers_fit_the_slots_and_their_buffers() {
    let ok = [range(0, None, 64), range(16, Some(48), 64)];
    assert!(check_feedback_buffers(2, &ok, &LIMITS).is_ok());
    assert!(matches!(
        check_feedback_buffers(0, &[], &LIMITS),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        check_feedback_buffers(3, &ok, &LIMITS),
        Err(CommandError::OverLimit {
            what: "maxTransformFeedbackBuffers",
            ..
        })
    ));
    let cases = [
        (range(2, None, 64), "misaligned"),
        (range(64, None, 64), "offset at the end"),
        (range(16, Some(64), 64), "past the end"),
        (range(0, Some(2048), 4096), "over the size limit"),
    ];
    for (bad, name) in cases {
        assert!(
            check_feedback_buffers(0, &[bad], &LIMITS).is_err(),
            "{name}"
        );
    }
}

#[test]
fn counters_fit_the_buffer_slots() {
    assert!(check_slots(0, 4, &LIMITS).is_ok());
    assert!(check_slots(3, 1, &LIMITS).is_ok());
    assert!(check_slots(3, 0, &LIMITS).is_ok());
    // The first slot has to exist even when no counters follow it.
    for (first, count) in [(3, 2), (4, 0), (u32::MAX, 0)] {
        let refused = check_slots(first, count, &LIMITS);
        assert!(
            matches!(
                refused,
                Err(CommandError::OverLimit {
                    what: "maxTransformFeedbackBuffers",
                    ..
                })
            ),
            "{count} from {first}: {refused:?}"
        );
    }
}

#[test]
fn byte_count_draws_need_support_and_a_stride_in_range() {
    assert!(check_byte_count_draw(16, 0, &LIMITS).is_ok());
    assert!(check_byte_count_draw(16, 8, &LIMITS).is_ok());
    assert!(matches!(
        check_byte_count_draw(0, 0, &LIMITS),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        check_byte_count_draw(1024, 0, &LIMITS),
        Err(CommandError::OverLimit { .. })
    ));
    assert!(matches!(
        check_byte_count_draw(16, 2, &LIMITS),
        Err(CommandError::Misaligned(_))
    ));
    let no_draw = FeedbackLimits {
        draw: false,
        ..LIMITS
    };
    assert!(matches!(
        check_byte_count_draw(16, 0, &no_draw),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn streams_are_below_the_stream_count() {
    assert!(check_stream(0, &LIMITS).is_ok());
    assert!(check_stream(3, &LIMITS).is_ok());
    assert!(matches!(
        check_stream(4, &LIMITS),
        Err(CommandError::OverLimit {
            what: "maxTransformFeedbackStreams",
            ..
        })
    ));
}
