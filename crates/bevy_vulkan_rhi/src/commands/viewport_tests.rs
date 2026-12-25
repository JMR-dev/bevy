//! Unit tests for viewport and scissor checks.

use ash::vk;

use super::viewport::{check_depth_bounds, check_scissors, check_viewports, ViewportLimits};
use super::CommandError;

fn limits(multi_viewport: bool) -> ViewportLimits {
    ViewportLimits {
        max_viewports: 16,
        max_dimensions: [4096, 4096],
        bounds: [-8192.0, 8191.0],
        multi_viewport,
        unrestricted_depth: false,
    }
}

fn viewport(x: f32, y: f32, width: f32, height: f32) -> vk::Viewport {
    vk::Viewport {
        x,
        y,
        width,
        height,
        min_depth: 0.0,
        max_depth: 1.0,
    }
}

#[test]
fn viewports_inside_the_limits_pass() {
    let flipped = viewport(0.0, 64.0, 64.0, -64.0);
    assert!(check_viewports(0, &[viewport(0.0, 0.0, 64.0, 64.0), flipped], &limits(true)).is_ok());
}

#[test]
fn bad_viewports_are_refused() {
    let cases = [
        viewport(0.0, 0.0, 0.0, 64.0),
        viewport(0.0, 0.0, 5000.0, 64.0),
        viewport(0.0, 0.0, 64.0, -5000.0),
        viewport(-9000.0, 0.0, 64.0, 64.0),
        viewport(8190.0, 0.0, 64.0, 64.0),
        viewport(0.0, 8190.0, 64.0, 64.0),
        viewport(0.0, -8190.0, 64.0, -64.0),
        vk::Viewport {
            max_depth: 1.5,
            ..viewport(0.0, 0.0, 64.0, 64.0)
        },
        vk::Viewport {
            min_depth: -0.5,
            ..viewport(0.0, 0.0, 64.0, 64.0)
        },
        viewport(f32::NAN, 0.0, 64.0, 64.0),
    ];
    for case in cases {
        assert!(
            check_viewports(0, &[case], &limits(true)).is_err(),
            "{case:?}"
        );
    }
}

#[test]
fn more_than_one_viewport_needs_multi_viewport() {
    let one = viewport(0.0, 0.0, 64.0, 64.0);
    assert!(matches!(
        check_viewports(0, &[one, one], &limits(false)),
        Err(CommandError::FeatureNotEnabled("multiViewport"))
    ));
    assert!(matches!(
        check_viewports(1, &[one], &limits(false)),
        Err(CommandError::FeatureNotEnabled("multiViewport"))
    ));
    assert!(matches!(
        check_viewports(16, &[one], &limits(true)),
        Err(CommandError::OverLimit { .. })
    ));
    assert!(check_viewports(0, &[], &limits(true)).is_err());
}

#[test]
fn scissors_stay_non_negative_and_in_range() {
    let rect = |x, y, width, height| vk::Rect2D {
        offset: vk::Offset2D { x, y },
        extent: vk::Extent2D { width, height },
    };
    assert!(check_scissors(0, &[rect(0, 0, 64, 64)], &limits(false)).is_ok());
    for case in [
        rect(-1, 0, 64, 64),
        rect(0, -1, 64, 64),
        rect(i32::MAX, 0, 1, 1),
        rect(0, 1, 1, u32::MAX),
    ] {
        assert!(
            check_scissors(0, &[case], &limits(false)).is_err(),
            "{case:?}"
        );
    }
    assert!(matches!(
        check_scissors(0, &[rect(0, 0, 1, 1); 2], &limits(false)),
        Err(CommandError::FeatureNotEnabled("multiViewport"))
    ));
}

#[test]
fn depth_leaves_0_to_1_only_if_unrestricted() {
    let unrestricted = ViewportLimits {
        unrestricted_depth: true,
        ..limits(true)
    };
    let deep = |min_depth, max_depth| vk::Viewport {
        min_depth,
        max_depth,
        ..viewport(0.0, 0.0, 64.0, 64.0)
    };
    assert!(check_viewports(0, &[deep(-2.0, 7.5)], &unrestricted).is_ok());
    assert!(check_viewports(0, &[deep(-2.0, 7.5)], &limits(true)).is_err());
    assert!(check_viewports(0, &[deep(f32::NAN, 1.0)], &unrestricted).is_err());

    assert!(check_depth_bounds(0.0, 1.0, false).is_ok());
    assert!(check_depth_bounds(-1.0, 1.0, false).is_err());
    assert!(check_depth_bounds(-1.0, 7.5, true).is_ok());
    for (min, max) in [(0.75, 0.25), (f32::NAN, 1.0), (0.0, f32::NAN)] {
        assert!(check_depth_bounds(min, max, false).is_err());
        assert!(check_depth_bounds(min, max, true).is_err());
    }
}
