//! Unit tests for the rate control and quality level rules.

use ash::vk;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::encode_rules::{check_control, check_parameters_level, ScopeQuality};
use super::{VideoCodingControl, VideoEncodeLimits, VideoRateControl, VideoRateLayer};
use crate::commands::CommandError;

fn limits() -> VideoEncodeLimits {
    VideoEncodeLimits {
        rate_control_modes: Mode::DISABLED | Mode::CBR | Mode::VBR,
        max_rate_control_layers: 2,
        max_bitrate: 10_000_000,
        max_quality_levels: 3,
        ..VideoEncodeLimits::default()
    }
}

const LAYER: VideoRateLayer = VideoRateLayer {
    average_bitrate: 1_000_000,
    max_bitrate: 1_000_000,
    frame_rate: (30, 1),
};

fn rate(mode: Mode, layers: &[VideoRateLayer]) -> VideoRateControl<'_> {
    VideoRateControl {
        mode,
        layers,
        virtual_buffer_size_ms: 1000,
        initial_virtual_buffer_size_ms: 500,
    }
}

fn control(rate_control: VideoRateControl<'_>) -> VideoCodingControl<'_> {
    VideoCodingControl {
        rate_control: Some(rate_control),
        ..VideoCodingControl::default()
    }
}

fn invalid(result: Result<(), CommandError>) -> bool {
    matches!(result, Err(CommandError::Invalid(_)))
}

#[test]
fn rate_control_modes_take_their_layers() {
    let limits = limits();
    let good = [
        rate(Mode::DEFAULT, &[]),
        rate(Mode::DISABLED, &[]),
        rate(Mode::CBR, &[LAYER]),
        rate(Mode::VBR, &[LAYER, LAYER]),
    ];
    for rate_control in good {
        assert!(
            check_control(&control(rate_control), &limits).is_ok(),
            "{rate_control:?}"
        );
    }
    let bad = [
        rate(Mode::DISABLED, &[LAYER]),
        rate(Mode::CBR, &[]),
        rate(Mode::CBR | Mode::VBR, &[LAYER]),
    ];
    for rate_control in bad {
        assert!(
            invalid(check_control(&control(rate_control), &limits)),
            "{rate_control:?}"
        );
    }
    let unsupported = VideoEncodeLimits {
        rate_control_modes: Mode::CBR,
        ..limits
    };
    assert!(invalid(check_control(
        &control(rate(Mode::VBR, &[LAYER])),
        &unsupported
    )));
}

#[test]
fn layers_fit_the_bitrate_and_the_mode() {
    let limits = limits();
    let vbr = VideoRateLayer {
        average_bitrate: 500_000,
        ..LAYER
    };
    assert!(check_control(&control(rate(Mode::VBR, &[vbr])), &limits).is_ok());
    assert!(invalid(check_control(
        &control(rate(Mode::CBR, &[vbr])),
        &limits
    )));
    let inverted = VideoRateLayer {
        average_bitrate: 2_000_000,
        ..LAYER
    };
    let fast = VideoRateLayer {
        average_bitrate: 20_000_000,
        max_bitrate: 20_000_000,
        ..LAYER
    };
    let still = VideoRateLayer {
        frame_rate: (30, 0),
        ..LAYER
    };
    for layer in [inverted, fast, still] {
        assert!(
            invalid(check_control(&control(rate(Mode::VBR, &[layer])), &limits)),
            "{layer:?}"
        );
    }
    let three = [LAYER; 3];
    assert!(matches!(
        check_control(&control(rate(Mode::CBR, &three)), &limits),
        Err(CommandError::OverLimit { .. })
    ));
}

#[test]
fn layered_rate_control_has_a_virtual_buffer() {
    let limits = limits();
    let empty = VideoRateControl {
        virtual_buffer_size_ms: 0,
        initial_virtual_buffer_size_ms: 0,
        ..rate(Mode::CBR, &[LAYER])
    };
    let overfull = VideoRateControl {
        initial_virtual_buffer_size_ms: 2000,
        ..rate(Mode::CBR, &[LAYER])
    };
    for rate_control in [empty, overfull] {
        assert!(invalid(check_control(&control(rate_control), &limits)));
    }
}

#[test]
fn parameters_are_made_for_a_level_the_encoder_has() {
    let limits = limits();
    assert!(check_parameters_level(false, Some(2), &limits).is_ok());
    for decodes in [false, true] {
        assert!(check_parameters_level(decodes, None, &limits).is_ok());
    }
    assert!(matches!(
        check_parameters_level(false, Some(3), &limits),
        Err(CommandError::OverLimit {
            what: "maxQualityLevels",
            value: 3,
            max: 2
        })
    ));
    assert!(matches!(
        check_parameters_level(true, Some(0), &limits),
        Err(CommandError::Invalid(
            "only encode session parameters have a quality level"
        ))
    ));
}

#[test]
fn encodes_need_the_level_a_scope_set_to_be_the_parameters() {
    let control = |reset, quality_level| VideoCodingControl {
        reset,
        quality_level,
        ..VideoCodingControl::default()
    };
    let after = |parameters, controls: &[VideoCodingControl<'_>]| {
        let mut scope = ScopeQuality::new(parameters);
        controls
            .iter()
            .for_each(|control| scope.note_control(control));
        scope.check_encode()
    };
    // Earlier lists may have set any level, so the caller vouches for it.
    assert!(after(1, &[]).is_ok());
    assert!(after(1, &[control(false, None)]).is_ok());
    assert!(after(0, &[control(true, None)]).is_ok());
    assert!(after(1, &[control(true, Some(1))]).is_ok());
    assert!(after(1, &[control(true, None), control(false, Some(1))]).is_ok());
    let mismatched = [
        after(1, &[control(true, None)]),
        after(0, &[control(true, Some(1))]),
        after(1, &[control(false, Some(1)), control(true, None)]),
    ];
    for result in mismatched {
        assert!(matches!(
            result,
            Err(CommandError::Invalid(
                "encodes run at the quality level their parameters were made for"
            ))
        ));
    }
}

#[test]
fn quality_levels_are_below_the_device_count() {
    let limits = limits();
    let level = |quality_level| VideoCodingControl {
        quality_level: Some(quality_level),
        ..VideoCodingControl::default()
    };
    assert!(check_control(&level(2), &limits).is_ok());
    assert!(matches!(
        check_control(&level(3), &limits),
        Err(CommandError::OverLimit { .. })
    ));
}
