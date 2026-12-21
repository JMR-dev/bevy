//! Rules for encode rate control, quality levels and bitstream ranges.
//! No Vulkan calls.

use ash::vk;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::{VideoCodingControl, VideoEncodeLimits, VideoRateControl, VideoRateLayer};
use crate::commands::CommandError;

/// Checks what a coding control sets against the encoder's limits.
pub(crate) fn check_control(
    control: &VideoCodingControl<'_>,
    limits: &VideoEncodeLimits,
) -> Result<(), CommandError> {
    if let Some(rate_control) = &control.rate_control {
        check_rate_control(rate_control, limits)?;
    }
    if let Some(level) = control.quality_level
        && level >= limits.max_quality_levels
    {
        return Err(CommandError::OverLimit {
            what: "maxQualityLevels",
            value: level,
            max: limits.max_quality_levels.saturating_sub(1),
        });
    }
    Ok(())
}

/// Checks a rate control's mode, layer count and virtual buffer.
pub(crate) fn check_rate_control(
    rate_control: &VideoRateControl<'_>,
    limits: &VideoEncodeLimits,
) -> Result<(), CommandError> {
    let mode = rate_control.mode;
    let layered = mode == Mode::CBR || mode == Mode::VBR;
    let plain = mode == Mode::DEFAULT || mode == Mode::DISABLED;
    if !(layered || plain) || !(mode == Mode::DEFAULT || limits.rate_control_modes.contains(mode)) {
        return Err(CommandError::Invalid(
            "the rate control mode is one the encoder offers",
        ));
    }
    if layered == rate_control.layers.is_empty() {
        return Err(CommandError::Invalid(
            "CBR and VBR take layers; other modes take none",
        ));
    }
    let count = u32::try_from(rate_control.layers.len()).unwrap_or(u32::MAX);
    if count > limits.max_rate_control_layers {
        return Err(CommandError::OverLimit {
            what: "maxRateControlLayers",
            value: count,
            max: limits.max_rate_control_layers,
        });
    }
    for layer in rate_control.layers {
        check_layer(layer, mode, limits.max_bitrate)?;
    }
    let buffer_ok = rate_control.virtual_buffer_size_ms > 0
        && rate_control.initial_virtual_buffer_size_ms <= rate_control.virtual_buffer_size_ms;
    if layered && !buffer_ok {
        return Err(CommandError::Invalid(
            "layered rate control has a virtual buffer it starts within",
        ));
    }
    Ok(())
}

fn check_layer(layer: &VideoRateLayer, mode: Mode, max_bitrate: u64) -> Result<(), CommandError> {
    let in_range = |bitrate: u64| (1..=max_bitrate).contains(&bitrate);
    let ordered = if mode == Mode::CBR {
        layer.average_bitrate == layer.max_bitrate
    } else {
        layer.average_bitrate <= layer.max_bitrate
    };
    let (numerator, denominator) = layer.frame_rate;
    if !in_range(layer.average_bitrate) || !in_range(layer.max_bitrate) || !ordered {
        return Err(CommandError::Invalid(
            "layer bitrates are within the encoder's and ordered for the mode",
        ));
    }
    if numerator == 0 || denominator == 0 {
        return Err(CommandError::Invalid("layer frame rates are positive"));
    }
    Ok(())
}

/// Where an encode writes its bitstream, and the alignments the profile
/// asks for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bitstream {
    pub offset: u64,
    pub range: u64,
    pub buffer_size: u64,
    pub offset_alignment: u64,
    pub size_alignment: u64,
}

/// Checks a bitstream range is non-empty, aligned and inside its buffer.
pub(crate) fn check_bitstream(bitstream: &Bitstream) -> Result<(), CommandError> {
    let aligned = |value: u64, alignment: u64| alignment == 0 || value.is_multiple_of(alignment);
    let fits = bitstream.offset < bitstream.buffer_size
        && bitstream.range <= bitstream.buffer_size - bitstream.offset.min(bitstream.buffer_size);
    if bitstream.range == 0
        || !fits
        || !aligned(bitstream.offset, bitstream.offset_alignment)
        || !aligned(bitstream.range, bitstream.size_alignment)
    {
        return Err(CommandError::Invalid(
            "bitstreams are aligned, non-empty ranges of their buffer",
        ));
    }
    Ok(())
}
