//! Unit tests for the attachments secondary lists inherit.

use ash::vk::Format;
use ash::vk::FormatFeatureFlags2 as Features;
use ash::vk::SampleCountFlags as Samples;

use super::inheritance_rules::{check_inherited, Inherited};
use super::CommandError;

const COLOR: Format = Format::R8G8B8A8_UNORM;
const DEPTH: Format = Format::D32_SFLOAT;
const STENCIL: Format = Format::S8_UINT;
const BOTH: Format = Format::D24_UNORM_S8_UINT;
const NONE: Format = Format::UNDEFINED;
const MAX_COLORS: u32 = 2;
/// A depth format this made-up device can't render to.
const UNRENDERABLE: Format = Format::D16_UNORM;

fn features(format: Format) -> Features {
    match format {
        COLOR => Features::COLOR_ATTACHMENT,
        DEPTH | STENCIL | BOTH => Features::DEPTH_STENCIL_ATTACHMENT,
        NONE => panic!("UNDEFINED has no features to ask for"),
        _ => Features::SAMPLED_IMAGE,
    }
}

fn inherited(colors: &[Format], depth: Format, stencil: Format) -> Inherited<'_> {
    Inherited {
        colors,
        depth,
        stencil,
        samples: Samples::TYPE_1,
    }
}

#[test]
fn attachments_take_formats_made_for_them() {
    let cases = [
        inherited(&[COLOR, NONE], DEPTH, NONE),
        inherited(&[], NONE, STENCIL),
        inherited(&[], BOTH, BOTH),
        inherited(&[], BOTH, NONE),
        inherited(&[], NONE, NONE),
    ];
    for case in cases {
        check_inherited(&case, MAX_COLORS, features).unwrap();
    }
}

/// Asserts `case` is refused with `CommandError::Invalid(reason)`.
fn assert_invalid(case: &Inherited<'_>, reason: &str) {
    let refused = check_inherited(case, MAX_COLORS, features);
    assert!(
        matches!(refused, Err(CommandError::Invalid(why)) if why == reason),
        "{case:?}: {refused:?}"
    );
}

#[test]
fn attachments_refuse_other_formats() {
    let color = "an inherited color format can't be a color attachment";
    let depth = "an inherited depth format can't be a depth attachment";
    let stencil = "an inherited stencil format can't be a stencil attachment";
    let pair = "inherited depth and stencil formats are the same when both are set";
    let cases = [
        (inherited(&[COLOR, DEPTH], NONE, NONE), color),
        (inherited(&[], COLOR, NONE), depth),
        (inherited(&[], STENCIL, NONE), depth),
        (inherited(&[], UNRENDERABLE, NONE), depth),
        (inherited(&[], NONE, COLOR), stencil),
        (inherited(&[], NONE, DEPTH), stencil),
        (inherited(&[], BOTH, STENCIL), pair),
    ];
    for (case, reason) in cases {
        assert_invalid(&case, reason);
    }
}

#[test]
fn colors_stay_within_the_devices_attachments() {
    for formats in [[COLOR; 3], [NONE; 3]] {
        let refused = check_inherited(&inherited(&formats, NONE, NONE), MAX_COLORS, features);
        assert!(
            matches!(
                refused,
                Err(CommandError::OverLimit {
                    what: "maxColorAttachments",
                    value: 3,
                    max: MAX_COLORS,
                })
            ),
            "{refused:?}"
        );
    }
}

#[test]
fn rendering_has_one_sample_count() {
    let with = |samples| Inherited {
        samples,
        ..inherited(&[COLOR], NONE, NONE)
    };
    assert!(check_inherited(&with(Samples::TYPE_64), MAX_COLORS, features).is_ok());
    for samples in [
        Samples::empty(),
        Samples::TYPE_1 | Samples::TYPE_4,
        Samples::from_raw(0x80),
    ] {
        let reason = "inherited rendering has exactly one sample count";
        assert_invalid(&with(samples), reason);
    }
}
