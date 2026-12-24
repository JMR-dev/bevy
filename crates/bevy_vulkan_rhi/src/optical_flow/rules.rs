//! Rules for optical flow sessions and executions against what the device
//! supports. No Vulkan calls.

use ash::vk;
use ash::vk::OpticalFlowGridSizeFlagsNV as Grid;
use ash::vk::OpticalFlowPerformanceLevelNV as Level;
use ash::vk::OpticalFlowSessionCreateFlagsNV as Flags;

use super::OpticalFlowSessionDesc;
use crate::commands::CommandError;

/// What `VkPhysicalDeviceOpticalFlowPropertiesNV` says sessions may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpticalFlowSupport {
    /// The block sizes flow vectors may cover.
    pub output_grids: Grid,
    /// The block sizes hints may cover.
    pub hint_grids: Grid,
    /// Whether sessions may take hints.
    pub hint: bool,
    /// Whether sessions may write costs.
    pub cost: bool,
    /// Whether sessions may estimate both directions.
    pub bidirectional: bool,
    /// Whether sessions may estimate a global flow.
    pub global_flow: bool,
    /// Smallest width and height.
    pub min_size: [u32; 2],
    /// Largest width and height.
    pub max_size: [u32; 2],
    /// Most regions of interest an execution may name; 0 for none.
    pub max_regions: u32,
}

impl OpticalFlowSupport {
    pub(crate) fn of(properties: &vk::PhysicalDeviceOpticalFlowPropertiesNV<'_>) -> Self {
        Self {
            output_grids: properties.supported_output_grid_sizes,
            hint_grids: properties.supported_hint_grid_sizes,
            hint: properties.hint_supported == vk::TRUE,
            cost: properties.cost_supported == vk::TRUE,
            bidirectional: properties.bidirectional_flow_supported == vk::TRUE,
            global_flow: properties.global_flow_supported == vk::TRUE,
            min_size: [properties.min_width, properties.min_height],
            max_size: [properties.max_width, properties.max_height],
            max_regions: properties.max_num_regions_of_interest,
        }
    }
}

/// Checks a session's size, grids and optional features against
/// `support`. Formats are checked against the device's lists apart.
pub(crate) fn check_session(
    desc: &OpticalFlowSessionDesc<'_>,
    support: &OpticalFlowSupport,
) -> Result<(), CommandError> {
    check_size(desc, support)?;
    check_values(desc)?;
    if !is_one_of(desc.output_grid_size, support.output_grids) {
        return Err(CommandError::Invalid(
            "the output grid is one supported size",
        ));
    }
    check_flags(desc.flags, support)?;
    let hinted = desc.flags.contains(Flags::ENABLE_HINT);
    if hinted && !is_one_of(desc.hint_grid_size, support.hint_grids) {
        return Err(CommandError::Invalid("the hint grid is one supported size"));
    }
    let costed = desc.flags.contains(Flags::ENABLE_COST);
    if costed && desc.cost_format == vk::Format::UNDEFINED {
        return Err(CommandError::Invalid(
            "sessions with costs name a cost format",
        ));
    }
    Ok(())
}

/// Checks a format query names uses, all of them defined.
pub(crate) fn check_usage(usage: vk::OpticalFlowUsageFlagsNV) -> Result<(), CommandError> {
    use vk::OpticalFlowUsageFlagsNV as Usage;
    let known = Usage::INPUT | Usage::OUTPUT | Usage::HINT | Usage::COST | Usage::GLOBAL_FLOW;
    if usage.is_empty() || !known.contains(usage) {
        return Err(CommandError::Invalid(
            "optical flow formats are asked for uses known here",
        ));
    }
    Ok(())
}

/// Checks the performance level and hint grid are defined values, used or
/// not.
fn check_values(desc: &OpticalFlowSessionDesc<'_>) -> Result<(), CommandError> {
    let level_known = matches!(
        desc.performance_level,
        Level::UNKNOWN | Level::SLOW | Level::MEDIUM | Level::FAST
    );
    let grids = Grid::TYPE_1X1 | Grid::TYPE_2X2 | Grid::TYPE_4X4 | Grid::TYPE_8X8;
    if !level_known || !grids.contains(desc.hint_grid_size) {
        return Err(CommandError::Invalid(
            "the performance level and hint grid are ones known here",
        ));
    }
    Ok(())
}

fn check_size(
    desc: &OpticalFlowSessionDesc<'_>,
    support: &OpticalFlowSupport,
) -> Result<(), CommandError> {
    let sizes = [("maxWidth", desc.width), ("maxHeight", desc.height)];
    for ((what, value), (min, max)) in sizes
        .into_iter()
        .zip(support.min_size.into_iter().zip(support.max_size))
    {
        if value < min {
            return Err(CommandError::Invalid(
                "sessions are at least the minimum width and height",
            ));
        }
        if value > max {
            return Err(CommandError::OverLimit { what, value, max });
        }
    }
    Ok(())
}

/// Whether `grid` is exactly one of the bits in `supported`.
fn is_one_of(grid: Grid, supported: Grid) -> bool {
    grid.as_raw().count_ones() == 1 && supported.contains(grid)
}

fn check_flags(flags: Flags, support: &OpticalFlowSupport) -> Result<(), CommandError> {
    let needs = [
        (Flags::ENABLE_HINT, support.hint),
        (Flags::ENABLE_COST, support.cost),
        (Flags::ENABLE_GLOBAL_FLOW, support.global_flow),
        (Flags::ALLOW_REGIONS, support.max_regions > 0),
        (Flags::BOTH_DIRECTIONS, support.bidirectional),
    ];
    let known = needs
        .iter()
        .fold(Flags::empty(), |all, &(flag, _)| all | flag);
    if !known.contains(flags) {
        return Err(CommandError::Invalid(
            "optical flow session flags are ones known here",
        ));
    }
    if needs
        .iter()
        .any(|&(flag, supported)| flags.contains(flag) && !supported)
    {
        return Err(CommandError::Invalid(
            "a session's optional features are ones the device supports",
        ));
    }
    Ok(())
}

/// Checks an execution's regions of interest: only for sessions that
/// allow them, and at most `max_regions`.
pub(crate) fn check_execute(
    regions: &[vk::Rect2D],
    session_flags: Flags,
    max_regions: u32,
) -> Result<(), CommandError> {
    if regions.is_empty() {
        return Ok(());
    }
    if !session_flags.contains(Flags::ALLOW_REGIONS) {
        return Err(CommandError::Invalid(
            "regions of interest need a session that allows them",
        ));
    }
    let count = u32::try_from(regions.len()).unwrap_or(u32::MAX);
    if count > max_regions {
        return Err(CommandError::OverLimit {
            what: "maxNumRegionsOfInterest",
            value: count,
            max: max_regions,
        });
    }
    Ok(())
}
