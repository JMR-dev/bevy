//! Unit tests for the rate control, quality level and bitstream rules.

use ash::vk;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::encode_rules::{check_bitstream, check_control, Bitstream};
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

#[test]
fn bitstreams_are_aligned_ranges_of_their_buffer() {
    let range = |offset, size| Bitstream {
        offset,
        range: size,
        buffer_size: 4096,
        offset_alignment: 256,
        size_alignment: 256,
    };
    assert!(check_bitstream(&range(0, 4096)).is_ok());
    assert!(check_bitstream(&range(256, 1024)).is_ok());
    for bad in [
        range(100, 1024),
        range(0, 1000),
        range(4096, 0),
        range(3840, 512),
        range(0, 0),
    ] {
        assert!(invalid(check_bitstream(&bad)), "{bad:?}");
    }
    assert_eq!(vk::VideoEncodeRateControlModeFlagsKHR::DEFAULT.as_raw(), 0);
}
