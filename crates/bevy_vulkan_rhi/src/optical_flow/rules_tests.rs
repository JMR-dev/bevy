//! Unit tests for the optical flow session and execution rules.

use ash::vk;
use ash::vk::OpticalFlowGridSizeFlagsNV as Grid;
use ash::vk::OpticalFlowPerformanceLevelNV as Level;
use ash::vk::OpticalFlowSessionCreateFlagsNV as Flags;

use super::rules::{check_execute, check_session, check_usage, OpticalFlowSupport};
use super::OpticalFlowSessionDesc;
use crate::commands::CommandError;

/// Grids of 1 and 4, hints on 8, and nothing optional.
const SUPPORT: OpticalFlowSupport = OpticalFlowSupport {
    output_grids: Grid::from_raw(Grid::TYPE_1X1.as_raw() | Grid::TYPE_4X4.as_raw()),
    hint_grids: Grid::TYPE_8X8,
    hint: false,
    cost: false,
    bidirectional: false,
    global_flow: false,
    min_size: [64, 32],
    max_size: [4096, 2048],
    max_regions: 0,
};

fn desc() -> OpticalFlowSessionDesc<'static> {
    OpticalFlowSessionDesc::new("flow", 128, 64, vk::Format::R8_UNORM, Grid::TYPE_4X4)
}

fn invalid(result: Result<(), CommandError>) -> bool {
    matches!(result, Err(CommandError::Invalid(_)))
}

#[test]
fn sessions_fit_the_size_range() {
    assert!(check_session(&desc(), &SUPPORT).is_ok());
    for (width, height) in [(63, 64), (128, 31)] {
        let small = OpticalFlowSessionDesc {
            width,
            height,
            ..desc()
        };
        assert!(invalid(check_session(&small, &SUPPORT)), "{width}x{height}");
    }
    for ((width, height), expected) in [
        ((4097, 64), ("maxWidth", 4097, 4096)),
        ((128, 2049), ("maxHeight", 2049, 2048)),
    ] {
        let large = OpticalFlowSessionDesc {
            width,
            height,
            ..desc()
        };
        let Err(CommandError::OverLimit { what, value, max }) = check_session(&large, &SUPPORT)
        else {
            panic!("{width}x{height} is over a limit");
        };
        assert_eq!((what, value, max), expected);
    }
}

#[test]
fn the_output_grid_is_one_supported_size() {
    for grid in [
        Grid::empty(),
        Grid::TYPE_2X2,
        Grid::TYPE_1X1 | Grid::TYPE_4X4,
    ] {
        let bad = OpticalFlowSessionDesc {
            output_grid_size: grid,
            ..desc()
        };
        assert!(invalid(check_session(&bad, &SUPPORT)), "{grid:?}");
    }
}

#[test]
fn optional_features_need_support() {
    let flags = [
        Flags::ENABLE_HINT,
        Flags::ENABLE_COST,
        Flags::ENABLE_GLOBAL_FLOW,
        Flags::ALLOW_REGIONS,
        Flags::BOTH_DIRECTIONS,
    ];
    for flag in flags {
        let flagged = OpticalFlowSessionDesc {
            flags: flag,
            hint_grid_size: Grid::TYPE_8X8,
            cost_format: vk::Format::R8_UNORM,
            ..desc()
        };
        assert!(invalid(check_session(&flagged, &SUPPORT)), "{flag:?}");
    }
    let everything = OpticalFlowSupport {
        hint: true,
        cost: true,
        bidirectional: true,
        global_flow: true,
        max_regions: 4,
        ..SUPPORT
    };
    let all = flags.iter().fold(Flags::empty(), |all, &flag| all | flag);
    let flagged = OpticalFlowSessionDesc {
        flags: all,
        hint_grid_size: Grid::TYPE_8X8,
        cost_format: vk::Format::R8_UNORM,
        ..desc()
    };
    assert!(check_session(&flagged, &everything).is_ok());
}

#[test]
fn hints_and_costs_name_their_grid_and_format() {
    let support = OpticalFlowSupport {
        hint: true,
        cost: true,
        ..SUPPORT
    };
    let wrong_hint = OpticalFlowSessionDesc {
        flags: Flags::ENABLE_HINT,
        hint_grid_size: Grid::TYPE_4X4,
        ..desc()
    };
    assert!(invalid(check_session(&wrong_hint, &support)));
    let no_cost_format = OpticalFlowSessionDesc {
        flags: Flags::ENABLE_COST,
        ..desc()
    };
    assert!(invalid(check_session(&no_cost_format, &support)));
}

#[test]
fn regions_need_a_session_that_allows_them() {
    let region = vk::Rect2D::default();
    assert!(check_execute(&[], Flags::empty(), 0).is_ok());
    assert!(invalid(check_execute(&[region], Flags::empty(), 4)));
    assert!(check_execute(&[region; 4], Flags::ALLOW_REGIONS, 4).is_ok());
    assert!(matches!(
        check_execute(&[region; 5], Flags::ALLOW_REGIONS, 4),
        Err(CommandError::OverLimit {
            what: "maxNumRegionsOfInterest",
            value: 5,
            max: 4
        })
    ));
}

#[test]
fn session_values_are_defined_ones() {
    let everything = OpticalFlowSupport {
        hint: true,
        cost: true,
        bidirectional: true,
        global_flow: true,
        max_regions: 1,
        ..SUPPORT
    };
    for level in [Level::UNKNOWN, Level::SLOW, Level::MEDIUM, Level::FAST] {
        let leveled = OpticalFlowSessionDesc {
            performance_level: level,
            ..desc()
        };
        assert!(check_session(&leveled, &everything).is_ok(), "{level:?}");
    }
    let flags = OpticalFlowSessionDesc {
        flags: Flags::from_raw(1 << 5),
        ..desc()
    };
    let level = OpticalFlowSessionDesc {
        performance_level: Level::from_raw(4),
        ..desc()
    };
    let unused_hint_grid = OpticalFlowSessionDesc {
        hint_grid_size: Grid::from_raw(1 << 4),
        ..desc()
    };
    for bad in [flags, level, unused_hint_grid] {
        assert!(invalid(check_session(&bad, &everything)), "{bad:?}");
    }
}

#[test]
fn format_queries_name_defined_uses() {
    use vk::OpticalFlowUsageFlagsNV as Usage;
    let all = Usage::INPUT | Usage::OUTPUT | Usage::HINT | Usage::COST | Usage::GLOBAL_FLOW;
    assert!(check_usage(Usage::INPUT).is_ok());
    assert!(check_usage(all).is_ok());
    for bad in [Usage::UNKNOWN, all | Usage::from_raw(1 << 5)] {
        assert!(invalid(check_usage(bad)), "{bad:?}");
    }
}
