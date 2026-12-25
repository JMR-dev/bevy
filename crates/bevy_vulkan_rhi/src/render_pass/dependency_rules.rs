//! Checks for the dependencies between a render pass's subpasses. No Vulkan
//! calls.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DependencyFlags as Flags;
use ash::vk::PipelineStageFlags2 as Stages;

use super::rules::keeps;
use super::{RenderPassError, SubpassDependency, SubpassDesc};
use crate::barrier::{all_graphics, each_stage, unsupported_accesses, FRAMEBUFFER_SPACE};
use crate::capabilities::capability::{Capability, Feature};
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
/// them, and that they reach what subpasses preserve. `has` says whether
/// a feature or extension is enabled.
pub(super) fn check_dependencies(
    dependencies: &[SubpassDependency],
    subpasses: &[SubpassDesc<'_>],
    has: impl Fn(Capability) -> bool,
) -> Result<(), RenderPassError> {
    for dependency in dependencies {
        check_ends(dependency, subpasses.len())?;
        check_feedback(dependency, &has)?;
        check_views(dependency, subpasses)?;
        check_own_stages(dependency)?;
        let (src, dst) = (dependency.src_subpass, dependency.dst_subpass);
        check_scope(src, dependency.src_stages, dependency.src_accesses, &has)?;
        check_scope(dst, dependency.dst_stages, dependency.dst_accesses, &has)?;
    }
    check_preserved(dependencies, subpasses)
}

/// Checks each subpass that preserves an attachment depends on an earlier
/// one that uses or preserves it.
fn check_preserved(
    dependencies: &[SubpassDependency],
    subpasses: &[SubpassDesc<'_>],
) -> Result<(), RenderPassError> {
    for (subpass, index) in subpasses.iter().zip(0_u32..) {
        // `SUBPASS_EXTERNAL` is past every subpass, so it's never earlier.
        let earlier: Vec<_> = dependencies
            .iter()
            .filter(|dependency| dependency.dst_subpass == index && dependency.src_subpass < index)
            .filter_map(|dependency| subpasses.get(dependency.src_subpass as usize))
            .collect();
        let kept = |&attachment: &u32| earlier.iter().any(|from| keeps(from, attachment));
        if !subpass.preserve.iter().all(kept) {
            return Err(RenderPassError::Invalid(
                "a subpass depends on an earlier one that keeps what it preserves",
            ));
        }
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
    has: impl Fn(Capability) -> bool,
) -> Result<(), RenderPassError> {
    let feature = Feature::ATTACHMENT_FEEDBACK_LOOP_LAYOUT;
    if dependency.flags.contains(Flags::FEEDBACK_LOOP_EXT) && !has(feature.into()) {
        return Err(RenderPassError::FeatureNotEnabled(feature.name()));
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
    has: impl Fn(Capability) -> bool,
) -> Result<(), RenderPassError> {
    if let Some(feature) = missing_stage_feature(stages, &has) {
        return Err(RenderPassError::FeatureNotEnabled(feature));
    }
    let in_subpass = subpass != vk::SUBPASS_EXTERNAL;
    let ray_queries = has(Feature::RAY_QUERY.into());
    let unsupported = unsupported_accesses(stages, accesses, ray_queries);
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
