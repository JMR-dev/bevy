//! Where indirect arguments may sit in a buffer, and how many draws one
//! call may make. No Vulkan calls.

use super::CommandError;

/// Bytes in a `VkDrawIndirectCommand`.
pub(crate) const DRAW: u32 = 16;
/// Bytes in a `VkDrawIndexedIndirectCommand`.
pub(crate) const DRAW_INDEXED: u32 = 20;
/// Bytes in a `VkDispatchIndirectCommand`.
pub(crate) const DISPATCH: u32 = 12;

/// Draw commands in a buffer: `count` of them, `stride` bytes apart from
/// `offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndirectDraws {
    /// Where the first command starts; a multiple of 4.
    pub offset: u64,
    /// How many to draw, or, when a count buffer says how many, the most.
    pub count: u32,
    /// Bytes from one command to the next; a multiple of 4 that holds a
    /// whole command, when more than one is read.
    pub stride: u32,
}

impl IndirectDraws {
    /// One command at `offset`.
    pub fn one(offset: u64) -> Self {
        Self {
            offset,
            count: 1,
            stride: 0,
        }
    }
}

/// What the device allows for indirect draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IndirectRules {
    pub max_draw_count: u32,
    pub multi_draw_indirect: bool,
}

/// Checks `size` bytes of arguments start on 4 bytes at `offset` and fit
/// a buffer of `buffer_size` bytes.
pub(crate) fn check_args(offset: u64, size: u64, buffer_size: u64) -> Result<(), CommandError> {
    check_offset(offset)?;
    if offset
        .checked_add(size)
        .is_some_and(|end| end <= buffer_size)
    {
        Ok(())
    } else {
        Err(CommandError::OutOfRange {
            offset,
            size,
            buffer_size,
        })
    }
}

/// Checks draws whose count the call gives: several need
/// `multiDrawIndirect`, at most `maxDrawIndirectCount` of them, and a
/// stride holding a whole command; the last command fits the buffer.
pub(crate) fn check_draws(
    draws: IndirectDraws,
    command_size: u32,
    buffer_size: u64,
    rules: IndirectRules,
) -> Result<(), CommandError> {
    if draws.count > 1 {
        if !rules.multi_draw_indirect {
            return Err(CommandError::FeatureNotEnabled("multiDrawIndirect"));
        }
        if draws.count > rules.max_draw_count {
            return Err(CommandError::OverLimit {
                what: "maxDrawIndirectCount",
                value: draws.count,
                max: rules.max_draw_count,
            });
        }
        check_stride(draws.stride, command_size)?;
    }
    check_span(draws, command_size, buffer_size)
}

/// Checks a call with `count` draws from the host makes fewer than `max`,
/// the device's `maxMultiDrawCount`: that limit is one past the most draws.
pub(super) fn check_multi_draw_count(count: u32, max: u32) -> Result<(), CommandError> {
    if count >= max {
        return Err(CommandError::OverLimit {
            what: "maxMultiDrawCount",
            value: count,
            max,
        });
    }
    Ok(())
}

/// Checks draws whose count the GPU reads, at most `draws.count` of them:
/// the stride always holds a whole command, and the most draws fit the
/// buffer.
pub(crate) fn check_counted(
    draws: IndirectDraws,
    command_size: u32,
    buffer_size: u64,
) -> Result<(), CommandError> {
    check_stride(draws.stride, command_size)?;
    check_span(draws, command_size, buffer_size)
}

fn check_stride(stride: u32, command_size: u32) -> Result<(), CommandError> {
    if !stride.is_multiple_of(4) {
        return Err(CommandError::Misaligned(
            "indirect strides are multiples of 4 bytes",
        ));
    }
    if stride < command_size {
        return Err(CommandError::Invalid(
            "an indirect stride holds a whole command",
        ));
    }
    Ok(())
}

/// Checks the bytes from the first command to the end of the last.
fn check_span(
    draws: IndirectDraws,
    command_size: u32,
    buffer_size: u64,
) -> Result<(), CommandError> {
    // Zero draws read nothing, so only the offset's alignment applies.
    let Some(before_last) = draws.count.checked_sub(1) else {
        return check_offset(draws.offset);
    };
    let span = u64::from(draws.stride) * u64::from(before_last) + u64::from(command_size);
    check_args(draws.offset, span, buffer_size)
}

fn check_offset(offset: u64) -> Result<(), CommandError> {
    if offset.is_multiple_of(4) {
        Ok(())
    } else {
        Err(CommandError::Misaligned(
            "indirect arguments start on a multiple of 4 bytes",
        ))
    }
}
