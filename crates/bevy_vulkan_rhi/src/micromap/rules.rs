//! Checks for opacity micromaps and their builds, made before Vulkan sees
//! them, and the packing of their triangles and indices. Pure: no Vulkan
//! calls.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use ash::vk;

/// Bytes of one packed micromap triangle.
pub const TRIANGLE_SIZE: u64 = 8;

/// Why a micromap, build or attachment was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MicromapError {
    /// `micromap` isn't enabled.
    #[error("VK_EXT_opacity_micromap isn't enabled")]
    NotEnabled,
    /// The description breaks a rule.
    #[error("{0}")]
    Invalid(&'static str),
    /// A value is past the device's limit.
    #[error("{what} is {value}, past the device's {max}")]
    Limit {
        /// The limit.
        what: &'static str,
        /// The value.
        value: u64,
        /// The limit's value.
        max: u64,
    },
}

/// How many states each micro-triangle's opacity has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OpacityFormat {
    /// Transparent or opaque: one bit each.
    TwoState,
    /// Transparent, opaque, or unknown leaning either way: two bits each.
    FourState,
}

impl OpacityFormat {
    /// Vulkan's form.
    pub fn raw(self) -> vk::OpacityMicromapFormatEXT {
        match self {
            Self::TwoState => vk::OpacityMicromapFormatEXT::TYPE_2_STATE,
            Self::FourState => vk::OpacityMicromapFormatEXT::TYPE_4_STATE,
        }
    }

    fn bits(self) -> u64 {
        match self {
            Self::TwoState => 1,
            Self::FourState => 2,
        }
    }

    fn raw_u16(self) -> u16 {
        // Both values are 1 or 2.
        self.raw().as_raw() as u16
    }
}

/// One triangle of a micromap: where its opacity data starts, and how
/// finely it is split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicromapTriangle {
    /// Bytes from the data's start to this triangle's.
    pub data_offset: u32,
    /// The triangle is split into `4^level` micro-triangles.
    pub subdivision_level: u16,
    /// The states each micro-triangle has.
    pub format: OpacityFormat,
}

/// Which micromap triangle, if any, a structure's triangle takes its
/// opacity from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpacityIndex {
    /// The micromap's triangle at this index.
    Triangle(u32),
    /// Wholly transparent, without a micromap triangle.
    FullyTransparent,
    /// Wholly opaque.
    FullyOpaque,
    /// Wholly unknown, transparent when forced to two states.
    UnknownTransparent,
    /// Wholly unknown, opaque when forced to two states.
    UnknownOpaque,
}

impl OpacityIndex {
    fn raw(self) -> Result<i32, MicromapError> {
        match self {
            Self::Triangle(index) => i32::try_from(index)
                .map_err(|_| MicromapError::Invalid("a micromap index is past i32")),
            Self::FullyTransparent => {
                Ok(vk::OpacityMicromapSpecialIndexEXT::FULLY_TRANSPARENT.as_raw())
            }
            Self::FullyOpaque => Ok(vk::OpacityMicromapSpecialIndexEXT::FULLY_OPAQUE.as_raw()),
            Self::UnknownTransparent => {
                Ok(vk::OpacityMicromapSpecialIndexEXT::FULLY_UNKNOWN_TRANSPARENT.as_raw())
            }
            Self::UnknownOpaque => {
                Ok(vk::OpacityMicromapSpecialIndexEXT::FULLY_UNKNOWN_OPAQUE.as_raw())
            }
        }
    }
}

/// The deepest subdivision the device builds, for each format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicromapLimits {
    /// For two-state triangles.
    pub max_two_state_level: u32,
    /// For four-state triangles.
    pub max_four_state_level: u32,
}

/// Bytes one triangle's opacity data takes; `u64::MAX` from level 32 on,
/// whose micro-triangles 64 bits can't count.
pub fn data_bytes(format: OpacityFormat, level: u16) -> u64 {
    1_u64
        .checked_shl(2 * u32::from(level))
        .map_or(u64::MAX, |micro_triangles| {
            (micro_triangles * format.bits()).div_ceil(8)
        })
}

/// `triangles` as the triangle array a build reads.
pub fn triangle_bytes(triangles: &[MicromapTriangle]) -> Vec<u8> {
    triangles
        .iter()
        .flat_map(|triangle| {
            let mut bytes = [0_u8; 8];
            bytes[..4].copy_from_slice(&triangle.data_offset.to_le_bytes());
            bytes[4..6].copy_from_slice(&triangle.subdivision_level.to_le_bytes());
            bytes[6..].copy_from_slice(&triangle.format.raw_u16().to_le_bytes());
            bytes
        })
        .collect()
}

/// `indices` as 32-bit indices, read with `UINT32`.
pub fn index_bytes(indices: &[OpacityIndex]) -> Result<Vec<u8>, MicromapError> {
    let mut bytes = Vec::with_capacity(indices.len() * 4);
    for index in indices {
        bytes.extend_from_slice(&index.raw()?.to_le_bytes());
    }
    Ok(bytes)
}

/// How many of `triangles` share each format and level, as a micromap
/// build declares them.
pub fn usage_counts(triangles: &[MicromapTriangle]) -> Vec<vk::MicromapUsageEXT> {
    count_usage(triangles.iter())
}

/// How many triangles a structure attaches of each format and level,
/// through `indices` into `triangles`; special indices count for none.
pub fn attached_usage_counts(
    indices: &[OpacityIndex],
    triangles: &[MicromapTriangle],
) -> Result<Vec<vk::MicromapUsageEXT>, MicromapError> {
    let mut attached = Vec::with_capacity(indices.len());
    for index in indices {
        if let OpacityIndex::Triangle(index) = *index {
            let triangle = triangles.get(index as usize).ok_or(MicromapError::Invalid(
                "an index is past the micromap's triangles",
            ))?;
            attached.push(triangle);
        }
    }
    Ok(count_usage(attached.into_iter()))
}

fn count_usage<'a>(
    triangles: impl Iterator<Item = &'a MicromapTriangle>,
) -> Vec<vk::MicromapUsageEXT> {
    let mut counts: BTreeMap<(OpacityFormat, u16), u32> = BTreeMap::new();
    for triangle in triangles {
        *counts
            .entry((triangle.format, triangle.subdivision_level))
            .or_default() += 1;
    }
    counts
        .into_iter()
        .map(|((format, level), count)| vk::MicromapUsageEXT {
            count,
            subdivision_level: u32::from(level),
            format: u32::from(format.raw_u16()),
        })
        .collect()
}

/// Checks `triangles` are there, read within `data_len` bytes, and stay
/// within the device's subdivision levels.
pub fn check_triangles(
    triangles: &[MicromapTriangle],
    data_len: u64,
    limits: MicromapLimits,
) -> Result<(), MicromapError> {
    if triangles.is_empty() {
        return Err(MicromapError::Invalid("a micromap has triangles"));
    }
    check_levels(triangles, limits)?;
    for triangle in triangles {
        let size = data_bytes(triangle.format, triangle.subdivision_level);
        let end = size.saturating_add(u64::from(triangle.data_offset));
        if end > data_len {
            return Err(MicromapError::Invalid(
                "a triangle's data runs past the data",
            ));
        }
    }
    Ok(())
}

/// Checks `triangles` stay within the device's subdivision levels.
pub(crate) fn check_levels(
    triangles: &[MicromapTriangle],
    limits: MicromapLimits,
) -> Result<(), MicromapError> {
    triangles.iter().try_for_each(|triangle| {
        check_level(
            triangle.format,
            u32::from(triangle.subdivision_level),
            limits,
        )
    })
}

/// Checks the usage `counts` of an attachment name a format micromaps
/// have, within the device's subdivision levels.
pub(crate) fn check_usage_levels(
    counts: &[vk::MicromapUsageEXT],
    limits: MicromapLimits,
) -> Result<(), MicromapError> {
    counts.iter().try_for_each(|usage| {
        let format = [OpacityFormat::TwoState, OpacityFormat::FourState]
            .into_iter()
            .find(|format| u32::from(format.raw_u16()) == usage.format)
            .ok_or(MicromapError::Invalid(
                "an attachment counts two-state or four-state triangles",
            ))?;
        check_level(format, usage.subdivision_level, limits)
    })
}

fn check_level(
    format: OpacityFormat,
    level: u32,
    limits: MicromapLimits,
) -> Result<(), MicromapError> {
    let (what, max) = match format {
        OpacityFormat::TwoState => (
            "a two-state triangle's subdivision level",
            limits.max_two_state_level,
        ),
        OpacityFormat::FourState => (
            "a four-state triangle's subdivision level",
            limits.max_four_state_level,
        ),
    };
    if level > max {
        return Err(MicromapError::Limit {
            what,
            value: u64::from(level),
            max: u64::from(max),
        });
    }
    Ok(())
}

/// Checks a structure's `count` triangles, attached without indices from
/// micromap triangle `base`, are among the micromap's `triangles`.
pub(crate) fn check_unindexed(base: u32, count: u32, triangles: u64) -> Result<(), MicromapError> {
    if count > 0 && u64::from(base) + u64::from(count) > triangles {
        return Err(MicromapError::Invalid(
            "without indices, an attachment's triangles are the micromap's",
        ));
    }
    Ok(())
}

/// Checks a micromap build's `flags` are defined ones.
pub(crate) fn check_build_flags(flags: vk::BuildMicromapFlagsEXT) -> Result<(), MicromapError> {
    use vk::BuildMicromapFlagsEXT as F;
    let known = F::PREFER_FAST_TRACE | F::PREFER_FAST_BUILD | F::ALLOW_COMPACTION;
    if !known.contains(flags) {
        return Err(MicromapError::Invalid(
            "micromap build flags are ones known here",
        ));
    }
    Ok(())
}
