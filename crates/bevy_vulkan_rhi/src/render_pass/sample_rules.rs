//! Checks for the sample counts of a subpass's attachments, and of the
//! pipelines that draw into them. No Vulkan calls.

use ash::vk::SampleCountFlags as Samples;

use super::rules::referenced;
use super::{AttachmentDesc, AttachmentReference, RenderPassError, SubpassDesc};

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
    /// The way of the features and extensions `is_on` says are enabled by
    /// name. An extension's rules hold whatever else is on, and AMD's
    /// include NVIDIA's.
    pub(crate) fn of(is_on: impl Fn(&str) -> bool) -> Self {
        let ways = [
            ("VK_AMD_mixed_attachment_samples", Self::Amd),
            ("VK_NV_framebuffer_mixed_samples", Self::Nvidia),
            ("multisampledRenderToSingleSampled", Self::Any),
        ];
        ways.into_iter()
            .find(|(name, _)| is_on(name))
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
