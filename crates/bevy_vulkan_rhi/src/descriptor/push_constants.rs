//! Push constant range rules, kept free of Vulkan calls so they can be
//! unit tested.

use ash::vk;

use super::known_values::check_stages;
use super::DescriptorError;

/// Checks a pipeline layout's push constant ranges: each aligned to 4
/// bytes, non-empty, with stages, inside `max_size`, and no stage in two
/// ranges.
pub fn check_ranges(
    ranges: &[vk::PushConstantRange],
    max_size: u32,
) -> Result<(), DescriptorError> {
    let mut seen = vk::ShaderStageFlags::empty();
    for range in ranges {
        check_aligned(range.offset, range.size)?;
        if range.stage_flags.is_empty() {
            return Err(DescriptorError::Invalid(
                "a push constant range needs stages",
            ));
        }
        check_stages(range.stage_flags)?;
        let end = range.offset.saturating_add(range.size);
        if end > max_size {
            return Err(DescriptorError::Limit {
                what: "maxPushConstantsSize",
                value: end,
                max: max_size,
            });
        }
        if seen.intersects(range.stage_flags) {
            return Err(DescriptorError::Invalid(
                "a stage can be in only one push constant range",
            ));
        }
        seen |= range.stage_flags;
    }
    Ok(())
}

/// Checks a push of `size` bytes at `offset` for `stages`: at least one
/// stage, each needing a range that holds the whole push, and every range
/// the push touches must have all its stages named.
pub fn check_push(
    ranges: &[vk::PushConstantRange],
    stages: vk::ShaderStageFlags,
    offset: u32,
    size: u32,
) -> Result<(), DescriptorError> {
    check_aligned(offset, size)?;
    if stages.is_empty() {
        return Err(DescriptorError::Invalid("a push names at least one stage"));
    }
    let end = offset.saturating_add(size);
    let touched = ranges
        .iter()
        .filter(|range| range.offset < end && offset < range.offset.saturating_add(range.size));
    for range in touched {
        if !stages.contains(range.stage_flags) {
            return Err(DescriptorError::Invalid(
                "a push must name every stage of the ranges it touches",
            ));
        }
    }
    let mut covered = vk::ShaderStageFlags::empty();
    for range in ranges {
        let holds = range.offset <= offset && end <= range.offset.saturating_add(range.size);
        if holds {
            covered |= range.stage_flags;
        }
    }
    if !covered.contains(stages) {
        return Err(DescriptorError::Invalid(
            "each pushed stage needs a range holding the whole push",
        ));
    }
    Ok(())
}

fn check_aligned(offset: u32, size: u32) -> Result<(), DescriptorError> {
    if size == 0 || !offset.is_multiple_of(4) || !size.is_multiple_of(4) {
        return Err(DescriptorError::Invalid(
            "push constant offsets and sizes are non-zero multiples of 4",
        ));
    }
    Ok(())
}
