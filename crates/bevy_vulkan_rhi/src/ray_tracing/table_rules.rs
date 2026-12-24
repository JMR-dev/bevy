//! Which groups each region of a shader binding table takes. Pure: no
//! Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::{RayTracingError, SbtGroups, ShaderGroup};

type S = vk::ShaderStageFlags;

/// A group of a finished pipeline. The stage indices of `group` count in
/// the pipeline or library that made it, so the stage a table asks about is
/// kept beside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MadeGroup {
    pub group: ShaderGroup,
    /// A general group's stage; empty for a hit group.
    pub general: S,
}

impl MadeGroup {
    /// `groups` as made from `stages`, which [`super::check_groups`] has
    /// checked them against.
    pub fn all(groups: &[ShaderGroup], stages: &[S]) -> Vec<Self> {
        let general = |group| match group {
            ShaderGroup::General(index) => stages.get(index as usize).copied(),
            ShaderGroup::Triangles { .. } | ShaderGroup::Procedural { .. } => None,
        };
        groups
            .iter()
            .map(|&group| Self {
                group,
                general: general(group).unwrap_or(S::empty()),
            })
            .collect()
    }
}

/// Checks each region of a table names groups of its kind among `made`, a
/// pipeline's groups.
pub(crate) fn check_table_groups(
    groups: &SbtGroups<'_>,
    made: &[MadeGroup],
) -> Result<(), RayTracingError> {
    let raygen = core::slice::from_ref(&groups.raygen);
    let regions = [
        (
            raygen,
            S::RAYGEN_KHR,
            "a table's ray generation record names a ray generation group",
        ),
        (
            groups.miss,
            S::MISS_KHR,
            "a table's miss records name miss groups",
        ),
        (
            groups.hit,
            S::empty(),
            "a table's hit records name hit groups",
        ),
        (
            groups.callable,
            S::CALLABLE_KHR,
            "a table's callable records name callable groups",
        ),
    ];
    for (named, general, reason) in regions {
        for &index in named {
            let group = made.get(index as usize).ok_or(RayTracingError::Invalid(
                "a table names a group past the pipeline's",
            ))?;
            if group.general != general {
                return Err(RayTracingError::Invalid(reason));
            }
        }
    }
    Ok(())
}
