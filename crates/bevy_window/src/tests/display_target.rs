use super::logged;
use crate::{
    DisplayTarget, ResolvedDisplayTarget, SurfaceColorSpace, SurfaceColorSpaces, TransferFunction,
};
use alloc::{format, vec::Vec};
use bevy_color::RgbPrimaries;
use SurfaceColorSpace::{ExtendedDisplayP3, ExtendedSrgb, Pq, ScRgbLinear, Srgb};

const ALL: [SurfaceColorSpace; 5] = [Srgb, ScRgbLinear, Pq, ExtendedSrgb, ExtendedDisplayP3];

/// The standards that each variant's documentation names say which primaries and which transfer
/// function belong to it.
#[test]
fn color_spaces_follow_their_standards() {
    let expected = [
        (Srgb, RgbPrimaries::BT709, TransferFunction::Srgb),
        (ScRgbLinear, RgbPrimaries::BT709, TransferFunction::Linear),
        (Pq, RgbPrimaries::BT2020, TransferFunction::Pq),
        (
            ExtendedSrgb,
            RgbPrimaries::BT709,
            TransferFunction::ExtendedSrgb,
        ),
        (
            ExtendedDisplayP3,
            RgbPrimaries::DISPLAY_P3,
            TransferFunction::ExtendedSrgb,
        ),
    ];
    for (color_space, primaries, transfer_function) in expected {
        assert_eq!(color_space.primaries(), primaries, "{color_space:?}");
        assert_eq!(
            color_space.transfer_function(),
            transfer_function,
            "{color_space:?}"
        );
        assert_eq!(color_space.is_hdr(), color_space != Srgb);
    }
}

fn resolved(
    color_space: SurfaceColorSpace,
    [paper_white, peak, min]: [f32; 3],
) -> ResolvedDisplayTarget {
    ResolvedDisplayTarget {
        color_space,
        paper_white_nits: paper_white,
        peak_luminance_nits: peak,
        min_luminance_nits: min,
    }
}

fn calibrated(paper_white: f32, peak: f32, min: f32) -> DisplayTarget {
    DisplayTarget {
        paper_white_nits: Some(paper_white),
        peak_luminance_nits: Some(peak),
        min_luminance_nits: Some(min),
        ..Default::default()
    }
}

/// SDR white is 100 nits (ITU-R BT.2035), PQ white 203 nits (ITU-R BT.2408), and a signal of 1.0
/// in scRGB is 80 nits (IEC 61966-2-2).
#[test]
fn uncalibrated_target_uses_the_defaults_of_the_color_space() {
    let expected = [
        (Srgb, [100.0, 100.0, 0.0]),
        (ScRgbLinear, [80.0, 1000.0, 0.0]),
        (Pq, [203.0, 1000.0, 0.0]),
        (ExtendedSrgb, [80.0, 1000.0, 0.0]),
        (ExtendedDisplayP3, [80.0, 1000.0, 0.0]),
    ];
    for (color_space, luminances) in expected {
        assert_eq!(
            DisplayTarget::default().resolve(color_space),
            resolved(color_space, luminances)
        );
    }
    assert_eq!(
        ResolvedDisplayTarget::default(),
        DisplayTarget::default().resolve(Srgb)
    );
}

#[test]
fn calibrated_luminance_is_used_as_is() {
    let target = calibrated(250.0, 1600.0, 0.005);
    assert_eq!(target.resolve(Pq), resolved(Pq, [250.0, 1600.0, 0.005]));
    let brightest = calibrated(300.0, 10_000.0, 0.0);
    assert_eq!(
        brightest.resolve(ScRgbLinear),
        resolved(ScRgbLinear, [300.0, 10_000.0, 0.0])
    );
}

#[test]
fn paper_white_lies_between_the_other_luminances() {
    let target = calibrated(400.0, 300.0, 500.0);
    assert_eq!(target.resolve(Pq), resolved(Pq, [400.0, 400.0, 400.0]));
}

/// The only test with luminances that aren't valid, since each warning appears once per process.
#[test]
fn luminance_that_no_display_has_is_replaced_and_reported_once() {
    let too_bright = calibrated(10_001.0, 20_000.0, 10_002.0);
    let negative = calibrated(-1.0, -2.0, -3.0);
    let not_finite = calibrated(f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
    let black = calibrated(0.0, 0.0, 0.0);
    let messages = logged(|| {
        for _ in 0..2 {
            assert_eq!(
                too_bright.resolve(Pq),
                resolved(Pq, [10_000.0, 10_000.0, 10_000.0])
            );
            for invalid in [negative, not_finite, black] {
                assert_eq!(invalid.resolve(Pq), resolved(Pq, [203.0, 1000.0, 0.0]));
            }
        }
    });
    let count = |text: &str| {
        messages
            .iter()
            .filter(|message| message.starts_with("WARN") && message.contains(text))
            .count()
    };
    assert_eq!(messages.len(), 6, "{messages:?}");
    for field in [
        "paper_white_nits",
        "peak_luminance_nits",
        "min_luminance_nits",
    ] {
        assert_eq!(count(&format!("DisplayTarget::{field} is ")), 2);
    }
    assert_eq!(count("paper_white_nits is 10001"), 1);
    assert_eq!(count("paper_white_nits is -1"), 1);
}

#[test]
fn set_holds_the_color_spaces_that_were_added() {
    assert_eq!(SurfaceColorSpaces::EMPTY.iter().count(), 0);
    for member in ALL {
        let set = SurfaceColorSpaces::EMPTY.with(member);
        assert_eq!(set.iter().collect::<Vec<_>>(), [member]);
        for color_space in ALL {
            assert_eq!(set.contains(color_space), color_space == member);
        }
    }
}

#[test]
fn set_lists_its_members_in_declaration_order() {
    let set = SurfaceColorSpaces::default()
        .with(ExtendedDisplayP3)
        .with(Pq)
        .with(Srgb)
        .with(Pq);
    assert_eq!(
        set.iter().collect::<Vec<_>>(),
        [Srgb, Pq, ExtendedDisplayP3]
    );
    assert_eq!(format!("{set:?}"), "[Srgb, Pq, ExtendedDisplayP3]");
}
