//! Rules for encode rate control and quality levels.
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
    match control.quality_level {
        Some(level) => check_quality_level(level, limits),
        None => Ok(()),
    }
}

fn check_quality_level(level: u32, limits: &VideoEncodeLimits) -> Result<(), CommandError> {
    if level >= limits.max_quality_levels {
        return Err(CommandError::OverLimit {
            what: "maxQualityLevels",
            value: level,
            max: limits.max_quality_levels.saturating_sub(1),
        });
    }
    Ok(())
}

/// Checks the quality level session parameters are made for: one the
/// encoder has, and none for a session that `decodes`.
pub(crate) fn check_parameters_level(
    decodes: bool,
    level: Option<u32>,
    limits: &VideoEncodeLimits,
) -> Result<(), CommandError> {
    match level {
        Some(_) if decodes => Err(CommandError::Invalid(
            "only encode session parameters have a quality level",
        )),
        Some(level) => check_quality_level(level, limits),
        None => Ok(()),
    }
}

/// The quality levels a coding scope's encodes must agree on.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScopeQuality {
    /// The level the scope's parameters were made for.
    parameters: u32,
    /// The session's level, once a control in the scope has set it. Until
    /// then it is whatever earlier lists left.
    session: Option<u32>,
}

impl ScopeQuality {
    /// A scope begun with parameters made for level `parameters`.
    pub fn new(parameters: u32) -> Self {
        Self {
            parameters,
            session: None,
        }
    }

    /// Notes a control: a reset returns the session to level 0, before
    /// any level the control sets.
    pub fn note_control(&mut self, control: &VideoCodingControl<'_>) {
        let reset = control.reset.then_some(0);
        self.session = control.quality_level.or(reset).or(self.session);
    }

    /// Checks an encode's levels agree, as far as the scope knows.
    pub fn check_encode(&self) -> Result<(), CommandError> {
        if self.session.is_some_and(|level| level != self.parameters) {
            return Err(CommandError::Invalid(
                "encodes run at the quality level their parameters were made for",
            ));
        }
        Ok(())
    }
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
