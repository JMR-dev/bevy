//! Synchronization2 barriers derived from how a resource is used before and
//! after, kept free of Vulkan calls so it can be unit tested.
//!
//! Callers describe each use of a resource as an [`Access`]. A set of
//! accesses either reads only or holds exactly one write, the rule the
//! derivation relies on.

use ash::vk;

pub use self::access::{Access, AccessInfo, Shader};
pub(crate) use self::stages::{all_graphics, each_stage, unsupported_accesses, FRAMEBUFFER_SPACE};

mod access;
#[cfg(test)]
mod access_tests;
mod stages;
#[cfg(test)]
mod stages_tests;

/// Stage and access masks for one barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarrierMasks {
    /// Stages that must finish first.
    pub src_stage: vk::PipelineStageFlags2,
    /// Writes to make available.
    pub src_access: vk::AccessFlags2,
    /// Stages that wait.
    pub dst_stage: vk::PipelineStageFlags2,
    /// Accesses the writes are made visible to.
    pub dst_access: vk::AccessFlags2,
}

/// Masks and layouts for one image barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageMasks {
    /// Stage and access masks.
    pub masks: BarrierMasks,
    /// Layout before the barrier.
    pub old_layout: vk::ImageLayout,
    /// Layout after the barrier.
    pub new_layout: vk::ImageLayout,
}

/// Whether an image's contents survive a barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    /// Keep the contents.
    Keep,
    /// Discard them, which lets the transition start from `UNDEFINED`.
    Discard,
}

/// Why accesses can't form a barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BarrierError {
    /// A set of accesses held a write and something else.
    #[error("a write must be the only access in its set")]
    WriteWithOtherAccesses,
    /// A set of image accesses needed different layouts.
    #[error("the accesses in one set need different image layouts")]
    LayoutMismatch,
    /// An image barrier named no access to come, and so no layout to change
    /// the image to.
    #[error("an image's layout changes to the one its next access needs, so name that access")]
    NoNewLayout,
}

/// Masks for a buffer or global memory barrier between `before` and `after`,
/// or `None` when no barrier is needed. Reads need one after other reads if one
/// of them is new: a write from earlier was only made visible to the others.
pub fn memory_masks(
    before: &[Access],
    after: &[Access],
) -> Result<Option<BarrierMasks>, BarrierError> {
    let before_writes = check_set(before)?;
    let after_writes = check_set(after)?;
    let new_reader = !after_writes && !covers(before, after);
    if before.is_empty() || !(before_writes || after_writes || new_reader) {
        return Ok(None);
    }
    Ok(Some(masks(before, after, before_writes || new_reader)))
}

/// Masks and layouts for an image barrier between `before` and `after`, or
/// `None` when no barrier is needed, as for [`memory_masks`]. A layout change is
/// itself a write, so it is made visible to `after` even when `before` only read.
pub fn image_masks(
    before: &[Access],
    after: &[Access],
    contents: Contents,
) -> Result<Option<ImageMasks>, BarrierError> {
    let before_writes = check_set(before)?;
    let after_writes = check_set(after)?;
    let old_layout = match contents {
        Contents::Keep => common_layout(before)?,
        Contents::Discard => vk::ImageLayout::UNDEFINED,
    };
    let new_layout = common_layout(after)?;
    let transition = old_layout != new_layout;
    if transition && new_layout == vk::ImageLayout::UNDEFINED {
        return Err(BarrierError::NoNewLayout);
    }
    let new_reader = !after_writes && !covers(before, after);
    if !transition && (before.is_empty() || !(before_writes || after_writes || new_reader)) {
        return Ok(None);
    }
    Ok(Some(ImageMasks {
        masks: masks(before, after, before_writes || transition || new_reader),
        old_layout,
        new_layout,
    }))
}

/// Masks for moving a buffer between queue families. Unlike
/// [`memory_masks`], these always exist: the release and acquire barriers are
/// needed even between reads.
pub(crate) fn buffer_ownership_masks(
    before: &[Access],
    after: &[Access],
) -> Result<BarrierMasks, BarrierError> {
    check_set(before)?;
    check_set(after)?;
    Ok(masks(before, after, true))
}

/// Masks and layouts for moving an image between queue families. Unlike
/// [`image_masks`], these always exist: the release and acquire barriers are
/// needed even between reads.
pub fn ownership_masks(
    before: &[Access],
    after: &[Access],
    contents: Contents,
) -> Result<ImageMasks, BarrierError> {
    let masks = buffer_ownership_masks(before, after)?;
    let old_layout = match contents {
        Contents::Keep => common_layout(before)?,
        Contents::Discard => vk::ImageLayout::UNDEFINED,
    };
    Ok(ImageMasks {
        masks,
        old_layout,
        new_layout: common_layout(after)?,
    })
}

/// As [`ownership_masks`], refusing a move that names no layout.
pub(crate) fn image_ownership_masks(
    before: &[Access],
    after: &[Access],
    contents: Contents,
) -> Result<ImageMasks, BarrierError> {
    let masks = ownership_masks(before, after, contents)?;
    if masks.new_layout == vk::ImageLayout::UNDEFINED {
        return Err(BarrierError::NoNewLayout);
    }
    Ok(masks)
}

/// Whether `set` writes; fails when a write shares the set.
fn check_set(set: &[Access]) -> Result<bool, BarrierError> {
    let writes = set.iter().any(|access| access.info().writes);
    if writes && set.len() > 1 {
        return Err(BarrierError::WriteWithOtherAccesses);
    }
    Ok(writes)
}

/// Whether what was made visible to `before` is visible to all of `after`: each
/// has its stages and accesses in common with one of `before`.
fn covers(before: &[Access], after: &[Access]) -> bool {
    after.iter().map(|access| access.info()).all(|next| {
        before
            .iter()
            .map(|access| access.info())
            .any(|last| last.stage.contains(next.stage) && last.access.contains(next.access))
    })
}

fn masks(before: &[Access], after: &[Access], make_visible: bool) -> BarrierMasks {
    let union =
        |set: &[Access], pick: fn(AccessInfo) -> (vk::PipelineStageFlags2, vk::AccessFlags2)| {
            set.iter().fold(
                (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
                |(stage, access), item| {
                    let (more_stage, more_access) = pick(item.info());
                    (stage | more_stage, access | more_access)
                },
            )
        };
    let writes_only = |info: AccessInfo| {
        let access = if info.writes {
            info.access
        } else {
            vk::AccessFlags2::NONE
        };
        (info.stage, access)
    };
    let (src_stage, src_access) = union(before, writes_only);
    let (dst_stage, dst_access) = union(after, |info| (info.stage, info.access));
    BarrierMasks {
        src_stage,
        src_access,
        dst_stage,
        dst_access: if make_visible {
            dst_access
        } else {
            vk::AccessFlags2::NONE
        },
    }
}

/// The layout every access in `set` can use; `UNDEFINED` for an empty set.
fn common_layout(set: &[Access]) -> Result<vk::ImageLayout, BarrierError> {
    let mut layouts = set.iter().map(|access| access.info().layout);
    let Some(first) = layouts.next() else {
        return Ok(vk::ImageLayout::UNDEFINED);
    };
    layouts
        .try_fold(first, shared_layout)
        .ok_or(BarrierError::LayoutMismatch)
}

/// The layout for what needs `a` and what needs `b`, if there is one.
fn shared_layout(a: vk::ImageLayout, b: vk::ImageLayout) -> Option<vk::ImageLayout> {
    let tested = vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL;
    let sampled = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    match (a, b) {
        _ if a == b => Some(a),
        // Shaders can sample a depth image in this layout, too.
        _ if [(tested, sampled), (sampled, tested)].contains(&(a, b)) => Some(tested),
        _ => None,
    }
}

#[cfg(test)]
mod accel_tests;
#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod micromap_tests;
#[cfg(test)]
mod optical_flow_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_tests;
