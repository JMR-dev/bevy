//! Checks for the dependencies between a render pass's subpasses. No Vulkan
//! calls.

use ash::vk;
use ash::vk::DependencyFlags as Flags;
use ash::vk::PipelineStageFlags2 as Stages;

use super::{RenderPassError, SubpassDependency, SubpassDesc};
use crate::barrier::{all_graphics, each_stage, unsupported_accesses, FRAMEBUFFER_SPACE};
use crate::commands::missing_stage_feature;

/// The flags dependencies between subpasses may have.
const FLAGS: Flags = Flags::from_raw(
    Flags::BY_REGION.as_raw()
        | Flags::VIEW_LOCAL.as_raw()
        | Flags::DEVICE_GROUP.as_raw()
        | Flags::FEEDBACK_LOOP_EXT.as_raw(),
);

/// Checks each of `dependencies` runs forward between `subpasses`, or from
/// or to work outside the pass, with flags, stages and accesses that suit
/// them. `is_on` says whether a feature or extension is enabled.
pub(super) fn check_dependencies(
    dependencies: &[SubpassDependency],
    subpasses: &[SubpassDesc<'_>],
    is_on: impl Fn(&str) -> bool,
) -> Result<(), RenderPassError> {
    for dependency in dependencies {
        check_ends(dependency, subpasses.len())?;
        check_feedback(dependency, &is_on)?;
        check_views(dependency, subpasses)?;
        check_own_stages(dependency)?;
        let (src, dst) = (dependency.src_subpass, dependency.dst_subpass);
        check_scope(src, dependency.src_stages, dependency.src_accesses, &is_on)?;
        check_scope(dst, dependency.dst_stages, dependency.dst_accesses, &is_on)?;
    }
    Ok(())
}

/// Checks the subpasses `dependency` names are among `subpasses` and in
/// order.
fn check_ends(dependency: &SubpassDependency, subpasses: usize) -> Result<(), RenderPassError> {
    let external = vk::SUBPASS_EXTERNAL;
    let (src, dst) = (dependency.src_subpass, dependency.dst_subpass);
    let named = |subpass: u32| subpass == external || (subpass as usize) < subpasses;
    first_broken(&[
        (named(src) && named(dst), "a dependency names no subpass"),
        (
            src != external || dst != external,
            "a dependency can't be external at both ends",
        ),
        (
            src == external || dst == external || src <= dst,
            "a dependency can't run from a later subpass to an earlier one",
        ),
    ])
}

/// Checks feedback loops are on if `dependency` is for one.
fn check_feedback(
    dependency: &SubpassDependency,
    is_on: impl Fn(&str) -> bool,
) -> Result<(), RenderPassError> {
    let feature = "attachmentFeedbackLoopLayout";
    if dependency.flags.contains(Flags::FEEDBACK_LOOP_EXT) && !is_on(feature) {
        return Err(RenderPassError::FeatureNotEnabled(feature));
    }
    Ok(())
}

/// Checks `dependency`'s flags and view offset suit the views of
/// `subpasses`, which hold those it names.
fn check_views(
    dependency: &SubpassDependency,
    subpasses: &[SubpassDesc<'_>],
) -> Result<(), RenderPassError> {
    let (src, dst) = (dependency.src_subpass, dependency.dst_subpass);
    let view_local = dependency.flags.contains(Flags::VIEW_LOCAL);
    let external = [src, dst].contains(&vk::SUBPASS_EXTERNAL);
    let multiview = subpasses.iter().any(|subpass| subpass.view_mask != 0);
    let own_views = subpasses
        .get(src as usize)
        .filter(|_| src == dst)
        .map_or(0, |subpass| subpass.view_mask.count_ones());
    first_broken(&[
        (
            FLAGS.contains(dependency.flags),
            "a dependency has a flag that isn't for subpasses",
        ),
        (
            !view_local || (multiview && !external),
            "a view-local dependency runs between multiview subpasses",
        ),
        (
            dependency.view_offset == 0 || (view_local && src != dst),
            "only a view-local dependency between two subpasses has a view offset",
        ),
        (
            own_views <= 1 || view_local,
            "a subpass with several views depends on itself view by view",
        ),
    ])
}

/// Checks the stages of `dependency` can wait for each other, if it is a
/// subpass's on itself.
fn check_own_stages(dependency: &SubpassDependency) -> Result<(), RenderPassError> {
    let from = each_stage(dependency.src_stages);
    let to = each_stage(dependency.dst_stages);
    let own = dependency.src_subpass == dependency.dst_subpass;
    let after_pixels = own && from.intersects(FRAMEBUFFER_SPACE);
    let by_region = dependency.flags.contains(Flags::BY_REGION);
    first_broken(&[
        (
            !after_pixels || FRAMEBUFFER_SPACE.contains(to),
            "within a subpass, only fragment shaders and attachments wait for them",
        ),
        (
            !after_pixels || to.is_empty() || by_region,
            "within a subpass, fragment shaders and attachments wait by region",
        ),
    ])
}

/// Checks one end of a dependency, in `subpass`: its stages run there, their
/// features are on, and they make its accesses.
fn check_scope(
    subpass: u32,
    stages: Stages,
    accesses: vk::AccessFlags2,
    is_on: impl Fn(&str) -> bool,
) -> Result<(), RenderPassError> {
    if let Some(feature) = missing_stage_feature(stages, &is_on) {
        return Err(RenderPassError::FeatureNotEnabled(feature));
    }
    let in_subpass = subpass != vk::SUBPASS_EXTERNAL;
    let unsupported = unsupported_accesses(stages, accesses, is_on("rayQuery"));
    first_broken(&[
        (
            !in_subpass || all_graphics(stages & !Stages::ALL_COMMANDS),
            "a subpass runs only the stages of graphics pipelines",
        ),
        (
            unsupported.is_empty(),
            "a dependency's stages don't make all of its accesses",
        ),
    ])
}

/// Refuses with the reason of the first of `rules` that doesn't hold.
fn first_broken(rules: &[(bool, &'static str)]) -> Result<(), RenderPassError> {
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(RenderPassError::Invalid(reason)),
        None => Ok(()),
    }
}
