//! Unit tests for the rate control and quality level rules.

use ash::vk;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::encode_rules::{check_control, check_parameters_level};
use super::{
    H264EncodeLimits, VideoCodingControl, VideoEncodeLimits, VideoRateControl, VideoRateLayer,
};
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
    let bad = [rate(Mode::DISABLED, &[LAYER]), rate(Mode::CBR, &[])];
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
    for (mode, limits) in [(Mode::VBR, &unsupported), (Mode::CBR | Mode::VBR, &limits)] {
        let checked = check_control(&control(rate(mode, &[LAYER])), limits);
        assert!(
            matches!(
                checked,
                Err(CommandError::Invalid(
                    "the rate control mode is one the encoder offers"
                ))
            ),
            "{mode:?}: {checked:?}"
        );
    }
}

#[test]
fn layered_modes_are_refused_when_they_need_the_gop() {
    let limits = VideoEncodeLimits {
        h264: H264EncodeLimits {
            requires_gop_remaining_frames: true,
            ..H264EncodeLimits::default()
        },
        ..limits()
    };
    for mode in [Mode::DEFAULT, Mode::DISABLED] {
        assert!(check_control(&control(rate(mode, &[])), &limits).is_ok());
    }
    for mode in [Mode::CBR, Mode::VBR] {
        assert!(matches!(
            check_control(&control(rate(mode, &[LAYER])), &limits),
            Err(CommandError::Invalid(
                "CBR and VBR on this encoder need the GOP's remaining frames, which scopes can't give"
            ))
        ));
    }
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
    let silent = VideoRateLayer {
        average_bitrate: 0,
        ..LAYER
    };
    let peaking = VideoRateLayer {
        max_bitrate: 20_000_000,
        ..LAYER
    };
    let at_rate = |frame_rate| VideoRateLayer {
        frame_rate,
        ..LAYER
    };
    let bitrates = "layer bitrates are within the encoder's and ordered for the mode";
    let rates = "layer frame rates are positive";
    for (layer, expected) in [
        (inverted, bitrates),
        (fast, bitrates),
        (silent, bitrates),
        (peaking, bitrates),
        (at_rate((30, 0)), rates),
        (at_rate((0, 1)), rates),
    ] {
        let checked = check_control(&control(rate(Mode::VBR, &[layer])), &limits);
        assert!(
            matches!(checked, Err(CommandError::Invalid(why)) if why == expected),
            "{layer:?}: {checked:?}"
        );
    }
    let three = [LAYER; 3];
    assert!(matches!(
        check_control(&control(rate(Mode::CBR, &three)), &limits),
        Err(CommandError::OverLimit {
            what: "maxRateControlLayers",
            value: 3,
            max: 2
        })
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
