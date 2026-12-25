//! Which polygon modes and blend operations a device draws with. The
//! recorder applies the same rules to dynamic state. No Vulkan calls.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::BlendOp as Op;

use super::graphics_check::at_most;
use super::{ColorTarget, GraphicsState, PipelineError};
use crate::capabilities::capability::{Capability, Feature};

type Parts = vk::GraphicsPipelineLibraryFlagsEXT;
/// What a device with `VK_EXT_blend_operation_advanced` allows of it.
type AdvancedLimits<'a> = vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT<'a>;

/// What a polygon mode needs enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PolygonNeed {
    Nothing,
    Feature(Feature),
    Extension(&'static CStr),
}

/// What drawing polygons in `mode` needs; `None` for a mode Vulkan doesn't
/// define.
pub(crate) fn polygon_mode_need(mode: vk::PolygonMode) -> Option<PolygonNeed> {
    match mode {
        vk::PolygonMode::FILL => Some(PolygonNeed::Nothing),
        vk::PolygonMode::LINE | vk::PolygonMode::POINT => {
            Some(PolygonNeed::Feature(Feature::FILL_MODE_NON_SOLID))
        }
        vk::PolygonMode::FILL_RECTANGLE_NV => {
            Some(PolygonNeed::Extension(ash::nv::fill_rectangle::NAME))
        }
        _ => None,
    }
}

/// Whether `op` is one of Vulkan 1.0's blend operations.
pub(crate) fn is_basic_blend(op: Op) -> bool {
    between(op, Op::ADD, Op::MAX)
}

/// Whether `op` is one `VK_EXT_blend_operation_advanced` adds.
fn is_advanced_blend(op: Op) -> bool {
    between(op, Op::ZERO_EXT, Op::BLUE_EXT)
}

/// Whether every device with `VK_EXT_blend_operation_advanced` has `op`,
/// not only those with `advancedBlendAllOperations`.
fn is_common_advanced_blend(op: Op) -> bool {
    between(op, Op::MULTIPLY_EXT, Op::EXCLUSION_EXT)
        || between(op, Op::HSL_HUE_EXT, Op::HSL_LUMINOSITY_EXT)
}

/// Whether a device with `VK_EXT_blend_operation_advanced` has `op`. It has
/// every operation with `all_operations`, its `advancedBlendAllOperations`.
pub(crate) fn has_blend(op: Op, all_operations: bool) -> bool {
    is_basic_blend(op) || is_common_advanced_blend(op) || (all_operations && is_advanced_blend(op))
}

fn between(op: Op, first: Op, last: Op) -> bool {
    (first.as_raw()..=last.as_raw()).contains(&op.as_raw())
}

/// Checks the polygon mode of `state`, and the blend operations its `parts`
/// fix. `has` says whether a feature or extension is enabled, and
/// `advanced` is `None` without `VK_EXT_blend_operation_advanced`.
pub(super) fn check_modes(
    state: &GraphicsState<'_>,
    parts: Parts,
    has: impl Fn(Capability) -> bool,
    advanced: Option<&AdvancedLimits<'_>>,
) -> Result<(), PipelineError> {
    check_polygon_mode(state.rasterization.polygon_mode, has)?;
    let dynamic = state
        .dynamic_states
        .contains(&vk::DynamicState::COLOR_BLEND_EQUATION_EXT);
    if parts.contains(Parts::FRAGMENT_OUTPUT_INTERFACE) && !dynamic {
        check_blend_ops(state.targets.colors, advanced)?;
    }
    Ok(())
}

fn check_polygon_mode(
    mode: vk::PolygonMode,
    has: impl Fn(Capability) -> bool,
) -> Result<(), PipelineError> {
    match polygon_mode_need(mode) {
        None => Err(PipelineError::Invalid("unknown polygon mode")),
        Some(PolygonNeed::Feature(feature)) if !has(feature.into()) => {
            Err(PipelineError::FeatureNotEnabled(feature.name()))
        }
        Some(PolygonNeed::Extension(name)) if !has(Capability::Extension(name)) => Err(
            PipelineError::NeedsExtension(Capability::Extension(name).name()),
        ),
        Some(_) => Ok(()),
    }
}

/// The color and alpha operations of one target.
type TargetOps = (Op, Op);

fn check_blend_ops(
    colors: &[ColorTarget],
    advanced: Option<&AdvancedLimits<'_>>,
) -> Result<(), PipelineError> {
    // An unblended target is passed on with the default operation.
    let ops: Vec<TargetOps> = colors
        .iter()
        .map(|target| {
            target
                .blend
                .map_or((Op::ADD, Op::ADD), |blend| (blend.color.op, blend.alpha.op))
        })
        .collect();
    let all = |holds: fn(Op) -> bool| {
        ops.iter()
            .all(|&(color, alpha)| holds(color) && holds(alpha))
    };
    if all(is_basic_blend) {
        return Ok(());
    }
    if !all(|op| is_basic_blend(op) || is_advanced_blend(op)) {
        return Err(PipelineError::Invalid("unknown blend operation"));
    }
    let limits = advanced.ok_or(PipelineError::NeedsExtension(
        "VK_EXT_blend_operation_advanced",
    ))?;
    check_advanced_ops(&ops, limits)
}

/// Checks `ops`, some of them advanced, stay within `limits`.
fn check_advanced_ops(ops: &[TargetOps], limits: &AdvancedLimits<'_>) -> Result<(), PipelineError> {
    let count = u32::try_from(ops.len()).unwrap_or(u32::MAX);
    let max = limits.advanced_blend_max_color_attachments;
    at_most(count, max, "advancedBlendMaxColorAttachments")?;
    let paired = ops
        .iter()
        .all(|&(color, alpha)| color == alpha || (is_basic_blend(color) && is_basic_blend(alpha)));
    let same = ops.windows(2).all(|pair| pair[0] == pair[1]);
    let all_operations = limits.advanced_blend_all_operations == vk::TRUE;
    let rules = [
        (
            paired,
            "advanced blending has one operation for color and alpha",
        ),
        (
            same || limits.advanced_blend_independent_blend == vk::TRUE,
            "the device blends every target with the same advanced operation",
        ),
        (
            ops.iter()
                .all(|&(color, _)| has_blend(color, all_operations)),
            "the device doesn't have that advanced blend operation",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some(&(_, reason)) => Err(PipelineError::Invalid(reason)),
        None => Ok(()),
    }
}
