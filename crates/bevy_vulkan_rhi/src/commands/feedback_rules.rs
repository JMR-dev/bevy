//! Transform feedback's rules for buffers, counters, byte-count draws and
//! streams. No Vulkan calls.

use super::CommandError;

/// What the device allows for transform feedback.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FeedbackLimits {
    pub max_buffers: u32,
    pub max_buffer_size: u64,
    pub max_data_stride: u32,
    pub max_streams: u32,
    /// `transformFeedbackDraw`.
    pub draw: bool,
}

/// Where one transform feedback buffer is captured into.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FeedbackRange {
    pub offset: u64,
    /// The bytes captured, or `None` for the rest of the buffer.
    pub size: Option<u64>,
    pub buffer_size: u64,
}

/// Checks buffers bound from slot `first`: there is at least one, they fit
/// the slots, start on 4 bytes inside their buffers, and capture at most
/// `maxTransformFeedbackBufferSize` bytes, all inside their buffers.
pub(crate) fn check_feedback_buffers(
    first: u32,
    ranges: &[FeedbackRange],
    limits: &FeedbackLimits,
) -> Result<(), CommandError> {
    if ranges.is_empty() {
        return Err(CommandError::Invalid(
            "a transform feedback bind names at least one buffer",
        ));
    }
    check_slots(first, ranges.len(), limits)?;
    for range in ranges {
        check_range(range, limits)?;
    }
    Ok(())
}

fn check_range(range: &FeedbackRange, limits: &FeedbackLimits) -> Result<(), CommandError> {
    if !range.offset.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "transform feedback buffers start on a multiple of 4 bytes",
        ));
    }
    let out_of_range = CommandError::OutOfRange {
        offset: range.offset,
        size: range.size.unwrap_or(0),
        buffer_size: range.buffer_size,
    };
    if range.offset >= range.buffer_size {
        return Err(out_of_range);
    }
    let Some(size) = range.size else {
        return Ok(());
    };
    if size > limits.max_buffer_size {
        return Err(CommandError::Invalid(
            "a transform feedback range is over maxTransformFeedbackBufferSize",
        ));
    }
    if range
        .offset
        .checked_add(size)
        .is_none_or(|end| end > range.buffer_size)
    {
        return Err(out_of_range);
    }
    Ok(())
}

/// Checks `count` buffer or counter slots from `first` exist, and `first`
/// itself even when `count` is zero.
pub(crate) fn check_slots(
    first: u32,
    count: usize,
    limits: &FeedbackLimits,
) -> Result<(), CommandError> {
    let end = u32::try_from(count.max(1))
        .ok()
        .and_then(|count| first.checked_add(count))
        .unwrap_or(u32::MAX);
    if end > limits.max_buffers {
        return Err(CommandError::OverLimit {
            what: "maxTransformFeedbackBuffers",
            value: end,
            max: limits.max_buffers,
        });
    }
    Ok(())
}

/// Checks a draw of the vertices a counter says were captured: the device
/// supports it, the stride is nonzero and within
/// `maxTransformFeedbackBufferDataStride`, and the counter's offset is on
/// 4 bytes.
pub(crate) fn check_byte_count_draw(
    vertex_stride: u32,
    counter_offset: u32,
    limits: &FeedbackLimits,
) -> Result<(), CommandError> {
    if !limits.draw {
        return Err(CommandError::Invalid(
            "the device can't draw from transform feedback counters",
        ));
    }
    if vertex_stride == 0 {
        return Err(CommandError::Invalid("a vertex stride is at least 1 byte"));
    }
    if vertex_stride > limits.max_data_stride {
        return Err(CommandError::OverLimit {
            what: "maxTransformFeedbackBufferDataStride",
            value: vertex_stride,
            max: limits.max_data_stride,
        });
    }
    if !counter_offset.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "a counter offset is a multiple of 4 bytes",
        ));
    }
    Ok(())
}

/// Checks `index` names one of the device's vertex streams.
pub(crate) fn check_stream(index: u32, limits: &FeedbackLimits) -> Result<(), CommandError> {
    if index >= limits.max_streams {
        return Err(CommandError::OverLimit {
            what: "maxTransformFeedbackStreams",
            value: index.saturating_add(1),
            max: limits.max_streams,
        });
    }
    Ok(())
}
