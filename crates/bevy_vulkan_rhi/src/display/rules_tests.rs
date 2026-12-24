//! Unit tests for checking a display-plane surface against what the
//! display and plane offer.

use ash::vk;
use ash::vk::Handle;

use super::rules::{
    check_mode_parameters, check_plane_surface, DisplayError, PlaneOffer, PlaneSurfaceDesc,
};

fn display() -> vk::DisplayKHR {
    vk::DisplayKHR::from_raw(7)
}

fn offer() -> PlaneOffer<'static> {
    PlaneOffer {
        display: display(),
        plane_count: 4,
        plane_displays: &[],
        current_stack_index: 2,
        reorder_possible: false,
        transforms: vk::SurfaceTransformFlagsKHR::IDENTITY,
        alpha: vk::DisplayPlaneAlphaFlagsKHR::OPAQUE | vk::DisplayPlaneAlphaFlagsKHR::GLOBAL,
        max_extent: 4096,
    }
}

fn desc() -> PlaneSurfaceDesc {
    PlaneSurfaceDesc {
        mode: vk::DisplayModeKHR::null(),
        plane_index: 1,
        stack_index: 2,
        transform: vk::SurfaceTransformFlagsKHR::IDENTITY,
        alpha: vk::DisplayPlaneAlphaFlagsKHR::OPAQUE,
        global_alpha: 1.0,
        extent: vk::Extent2D {
            width: 3200,
            height: 2000,
        },
    }
}

fn with_display(displays: &[vk::DisplayKHR]) -> PlaneOffer<'_> {
    PlaneOffer {
        plane_displays: displays,
        ..offer()
    }
}

#[test]
fn a_matching_description_fits() {
    let shown = [display()];
    assert!(check_plane_surface(&desc(), &with_display(&shown)).is_ok());
}

#[test]
fn mismatches_are_named() {
    let shown = [display()];
    let cases = [
        (
            PlaneSurfaceDesc {
                plane_index: 4,
                ..desc()
            },
            "plane index",
        ),
        (
            PlaneSurfaceDesc {
                stack_index: 0,
                ..desc()
            },
            "stack index",
        ),
        (
            PlaneSurfaceDesc {
                alpha: vk::DisplayPlaneAlphaFlagsKHR::PER_PIXEL,
                ..desc()
            },
            "alpha mode",
        ),
        (
            PlaneSurfaceDesc {
                alpha: vk::DisplayPlaneAlphaFlagsKHR::OPAQUE
                    | vk::DisplayPlaneAlphaFlagsKHR::GLOBAL,
                ..desc()
            },
            "alpha mode",
        ),
        (
            PlaneSurfaceDesc {
                alpha: vk::DisplayPlaneAlphaFlagsKHR::GLOBAL,
                global_alpha: 1.5,
                ..desc()
            },
            "global alpha",
        ),
        (
            PlaneSurfaceDesc {
                transform: vk::SurfaceTransformFlagsKHR::ROTATE_90,
                ..desc()
            },
            "transform",
        ),
        (
            PlaneSurfaceDesc {
                extent: vk::Extent2D {
                    width: 8192,
                    height: 2000,
                },
                ..desc()
            },
            "extent",
        ),
    ];
    for (bad, what) in cases {
        let refused = check_plane_surface(&bad, &with_display(&shown));
        assert!(
            matches!(refused, Err(DisplayError::Unsupported(named)) if named == what),
            "{what}: {refused:?}"
        );
    }
}

#[test]
fn the_plane_must_show_the_display() {
    assert!(matches!(
        check_plane_surface(&desc(), &offer()),
        Err(DisplayError::Unsupported("plane for this display"))
    ));
}

#[test]
fn reorderable_planes_take_any_stack_index() {
    let shown = [display()];
    let reorderable = PlaneOffer {
        reorder_possible: true,
        ..with_display(&shown)
    };
    let restacked = PlaneSurfaceDesc {
        stack_index: 0,
        ..desc()
    };
    assert!(check_plane_surface(&restacked, &reorderable).is_ok());
}

#[test]
fn a_mode_needs_an_area_and_a_refresh_rate() {
    let parameters = |width, height, refresh_rate| vk::DisplayModeParametersKHR {
        visible_region: vk::Extent2D { width, height },
        refresh_rate,
    };
    assert!(check_mode_parameters(&parameters(1, 1, 1)).is_ok());
    for empty in [
        parameters(0, 1080, 60_000),
        parameters(1920, 0, 60_000),
        parameters(1920, 1080, 0),
    ] {
        assert!(matches!(
            check_mode_parameters(&empty),
            Err(DisplayError::Unsupported("mode size or refresh rate"))
        ));
    }
}
