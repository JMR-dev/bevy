//! Unit tests for the checks on discard rectangles, viewport W scalings
//! and exclusive scissors.

use ash::vk;

use super::viewport_extras::{check_viewport_extras, ViewportExtraLimits, ViewportExtras};
use super::PipelineError;

const RECT: vk::Rect2D = vk::Rect2D {
    offset: vk::Offset2D { x: 0, y: 0 },
    extent: vk::Extent2D {
        width: 8,
        height: 8,
    },
};
const SCALING: vk::ViewportWScalingNV = vk::ViewportWScalingNV {
    xcoeff: 0.0,
    ycoeff: 0.0,
};

fn all() -> ViewportExtraLimits {
    ViewportExtraLimits {
        max_discard_rectangles: Some(2),
        w_scaling: true,
        exclusive_scissor: true,
        max_viewports: 16,
    }
}

#[test]
fn nothing_extra_needs_nothing() {
    let none = ViewportExtraLimits::default();
    assert_eq!(
        check_viewport_extras(&ViewportExtras::default(), 1, &none),
        Ok(())
    );
}

#[test]
fn each_extra_needs_its_extension_or_feature() {
    let none = ViewportExtraLimits::default();
    let discard = ViewportExtras {
        discard_rectangles: Some((vk::DiscardRectangleModeEXT::EXCLUSIVE, &[RECT])),
        ..ViewportExtras::default()
    };
    let w_scaling = ViewportExtras {
        w_scalings: Some(&[SCALING]),
        ..ViewportExtras::default()
    };
    let exclusive = ViewportExtras {
        exclusive_scissors: Some(&[RECT]),
        ..ViewportExtras::default()
    };
    assert_eq!(
        check_viewport_extras(&discard, 1, &none),
        Err(PipelineError::NeedsExtension("VK_EXT_discard_rectangles"))
    );
    assert_eq!(
        check_viewport_extras(&w_scaling, 1, &none),
        Err(PipelineError::NeedsExtension("VK_NV_clip_space_w_scaling"))
    );
    assert_eq!(
        check_viewport_extras(&exclusive, 1, &none),
        Err(PipelineError::FeatureNotEnabled("exclusiveScissor"))
    );
    for extras in [discard, w_scaling, exclusive] {
        assert_eq!(check_viewport_extras(&extras, 1, &all()), Ok(()));
    }
}

#[test]
fn discard_rectangles_stay_within_the_device_maximum() {
    let three = [RECT; 3];
    let extras = ViewportExtras {
        discard_rectangles: Some((vk::DiscardRectangleModeEXT::INCLUSIVE, &three)),
        ..ViewportExtras::default()
    };
    assert!(matches!(
        check_viewport_extras(&extras, 1, &all()),
        Err(PipelineError::Limit { .. })
    ));
}

#[test]
fn scalings_and_exclusive_scissors_cover_every_viewport() {
    let w_scaling = ViewportExtras {
        w_scalings: Some(&[SCALING]),
        ..ViewportExtras::default()
    };
    let exclusive = ViewportExtras {
        exclusive_scissors: Some(&[RECT]),
        ..ViewportExtras::default()
    };
    for extras in [w_scaling, exclusive] {
        assert!(matches!(
            check_viewport_extras(&extras, 2, &all()),
            Err(PipelineError::Invalid(_))
        ));
    }
}

#[test]
fn rectangles_start_at_non_negative_offsets() {
    let behind = vk::Rect2D {
        offset: vk::Offset2D { x: -1, y: 0 },
        ..RECT
    };
    let extras = ViewportExtras {
        exclusive_scissors: Some(&[behind]),
        ..ViewportExtras::default()
    };
    assert!(matches!(
        check_viewport_extras(&extras, 1, &all()),
        Err(PipelineError::Invalid(_))
    ));
}
