//! Checks for the sample counts of a subpass's attachments, and of the
//! pipelines that draw into them. No Vulkan calls.

use ash::vk::{CoverageReductionModeNV, SampleCountFlags as Samples};

use super::rules::referenced;
use super::{AttachmentDesc, AttachmentReference, RenderPassError, SubpassDesc};
use crate::capabilities::capability::{Capability, Feature};
use crate::device::MixedSamples;

/// How far the device lets the sample counts of a subpass's colors, depth
/// and pipelines differ from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleMixing {
    /// Not at all.
    None,
    /// As `VK_NV_framebuffer_mixed_samples` does: pipelines have at least
    /// the color samples, and the depth samples when they test depth.
    Nvidia,
    /// As `VK_AMD_mixed_attachment_samples` does: pipelines have the most
    /// samples any attachment has.
    Amd,
    /// Freely, with `multisampledRenderToSingleSampled` and neither
    /// extension.
    Any,
}

impl SampleMixing {
    /// The way of the features and extensions `has` says are enabled. An
    /// extension's rules hold whatever else is on, and AMD's include
    /// NVIDIA's.
    pub(crate) fn of(has: impl Fn(Capability) -> bool) -> Self {
        let ways = [
            (
                Capability::Extension(ash::amd::mixed_attachment_samples::NAME),
                Self::Amd,
            ),
            (
                Capability::Extension(ash::nv::framebuffer_mixed_samples::NAME),
                Self::Nvidia,
            ),
            (
                Capability::Feature(Feature::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED),
                Self::Any,
            ),
        ];
        ways.into_iter()
            .find(|(needed, _)| has(*needed))
            .map_or(Self::None, |(_, way)| way)
    }
}

/// The sample counts of a subpass's attachments; `None` without any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SubpassSamples {
    /// The most any color attachment has.
    pub color: Option<Samples>,
    pub depth_stencil: Option<Samples>,
}

impl SubpassSamples {
    /// The counts `subpass` uses of `attachments`.
    pub(crate) fn of(subpass: &SubpassDesc<'_>, attachments: &[AttachmentDesc]) -> Self {
        let count =
            |reference: &AttachmentReference| Some(referenced(reference, attachments)?.samples);
        Self {
            color: subpass.colors.iter().filter_map(count).max(),
            depth_stencil: subpass.depth_stencil.as_ref().and_then(count),
        }
    }
}

/// Checks `subpass` mixes the sample counts of `attachments` no further
/// than `mixing` lets it, and resolves many samples into one. Its colors
/// differ from each other only with `mixed_colors`.
pub(super) fn check_subpass_samples(
    subpass: &SubpassDesc<'_>,
    attachments: &[AttachmentDesc],
    mixing: SampleMixing,
    mixed_colors: bool,
) -> Result<(), RenderPassError> {
    let samples = SubpassSamples::of(subpass, attachments);
    let same_colors = subpass
        .colors
        .iter()
        .filter_map(|color| referenced(color, attachments))
        .all(|color| Some(color.samples) == samples.color);
    if !same_colors && !mixed_colors {
        return Err(RenderPassError::Invalid(
            "a subpass's color attachments have one sample count",
        ));
    }
    if let (Some(color), Some(depth)) = (samples.color, samples.depth_stencil) {
        check_color_and_depth(color, depth, mixing)?;
    }
    for (color, resolve) in subpass.colors.iter().zip(subpass.resolves) {
        if let Some(resolve) = referenced(resolve, attachments) {
            check_resolve(referenced(color, attachments), resolve)?;
        }
    }
    Ok(())
}

fn check_color_and_depth(
    color: Samples,
    depth: Samples,
    mixing: SampleMixing,
) -> Result<(), RenderPassError> {
    match mixing {
        SampleMixing::None if color != depth => Err(RenderPassError::Invalid(
            "a subpass's color and depth attachments have one sample count",
        )),
        SampleMixing::Nvidia | SampleMixing::Amd if color > depth => Err(RenderPassError::Invalid(
            "mixed samples need as many depth samples as color, or more",
        )),
        _ => Ok(()),
    }
}

/// Checks `color`, the color attachment beside `resolve`, can resolve into
/// it.
fn check_resolve(
    color: Option<&AttachmentDesc>,
    resolve: &AttachmentDesc,
) -> Result<(), RenderPassError> {
    let Some(color) = color else {
        return Err(RenderPassError::Invalid(
            "an unused color attachment has nothing to resolve",
        ));
    };
    if color.samples == Samples::TYPE_1 || resolve.samples != Samples::TYPE_1 {
        return Err(RenderPassError::Invalid(
            "resolves go from several samples to one",
        ));
    }
    if color.format != resolve.format {
        return Err(RenderPassError::Invalid(
            "a resolve attachment has its color attachment's format",
        ));
    }
    Ok(())
}

/// How a pipeline samples what it draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PipelineSamples {
    pub count: Samples,
    /// Whether it tests depth, depth bounds or stencil.
    pub tests_depth_stencil: bool,
}

/// Checks a pipeline can draw into a subpass whose attachments have
/// `subpass`'s sample counts. Without attachments, it has one of the
/// counts in `unattached`.
pub(crate) fn check_pipeline_samples(
    pipeline: PipelineSamples,
    subpass: SubpassSamples,
    mixing: SampleMixing,
    unattached: Samples,
) -> Result<(), RenderPassError> {
    let count = pipeline.count;
    let most = subpass.color.max(subpass.depth_stencil);
    let Some(most) = most else {
        return if unattached.contains(count) {
            Ok(())
        } else {
            Err(RenderPassError::Invalid(
                "a subpass without attachments takes framebufferNoAttachmentsSampleCounts",
            ))
        };
    };
    match mixing {
        SampleMixing::None | SampleMixing::Amd if count != most => Err(RenderPassError::Invalid(
            "a subpass pipeline has its attachments' sample count",
        )),
        SampleMixing::Nvidia => check_nvidia_samples(pipeline, subpass),
        _ => Ok(()),
    }
}

/// Checks a pipeline of `count` samples can draw into a subpass with
/// `subpass`'s, reducing coverage by `mode`, or any if that is dynamic, on a
/// device that lists what it can mix. Counts that are all the same aren't
/// listed, since that is no mix.
pub(crate) fn check_listed_mix(
    count: Samples,
    subpass: SubpassSamples,
    mode: Option<CoverageReductionModeNV>,
    listed: &[MixedSamples],
) -> Result<(), RenderPassError> {
    let is_count = |samples: Option<Samples>| samples.is_none_or(|samples| samples == count);
    let is_mixed = !(is_count(subpass.color) && is_count(subpass.depth_stencil));
    let is_listed = listed.iter().any(|mix| {
        mode.is_none_or(|mode| mix.coverage_reduction_mode == mode)
            && mix.rasterization_samples == count
            && mix.color_samples == subpass.color.unwrap_or_default()
            && mix.depth_stencil_samples == subpass.depth_stencil.unwrap_or_default()
    });
    if is_mixed && !is_listed {
        return Err(RenderPassError::Invalid(
            "the device doesn't list this mix of sample counts",
        ));
    }
    Ok(())
}

fn check_nvidia_samples(
    pipeline: PipelineSamples,
    subpass: SubpassSamples,
) -> Result<(), RenderPassError> {
    let depth = subpass.depth_stencil.unwrap_or(pipeline.count);
    if pipeline.tests_depth_stencil && pipeline.count != depth {
        return Err(RenderPassError::Invalid(
            "a pipeline that tests depth or stencil has their sample count",
        ));
    }
    if subpass.color.is_some_and(|color| pipeline.count < color) {
        return Err(RenderPassError::Invalid(
            "a pipeline has as many samples as its color attachments, or more",
        ));
    }
    Ok(())
}
