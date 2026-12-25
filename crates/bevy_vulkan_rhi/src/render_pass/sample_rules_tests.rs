//! Unit tests for the sample counts of subpasses and their pipelines.

use ash::vk;
use ash::vk::SampleCountFlags as Samples;

use super::sample_rules::{
    check_listed_mix, check_pipeline_samples, check_subpass_samples, PipelineSamples, SampleMixing,
    SubpassSamples,
};
use super::{AttachmentDesc, AttachmentReference, RenderPassError, SubpassDesc};
use crate::device::MixedSamples;

const ONE: Samples = Samples::TYPE_1;
const TWO: Samples = Samples::TYPE_2;
const FOUR: Samples = Samples::TYPE_4;

fn attachment(samples: Samples) -> AttachmentDesc {
    let format = vk::Format::R8G8B8A8_UNORM;
    AttachmentDesc {
        samples,
        ..AttachmentDesc::new(format, vk::ImageLayout::GENERAL)
    }
}

fn reference(index: u32) -> AttachmentReference {
    AttachmentReference::new(index, vk::ImageLayout::GENERAL)
}

/// Checks a subpass with two colors and a depth of these sample counts.
fn check_mix(
    [first, second, depth]: [Samples; 3],
    mixing: SampleMixing,
    mixed_colors: bool,
) -> Result<(), RenderPassError> {
    let colors = [reference(0), AttachmentReference::UNUSED, reference(1)];
    let subpass = SubpassDesc {
        depth_stencil: Some(reference(2)),
        ..SubpassDesc::colors(&colors)
    };
    let attachments = [first, second, depth].map(attachment);
    check_subpass_samples(&subpass, &attachments, mixing, mixed_colors)
}

#[test]
fn attachments_mix_sample_counts_as_far_as_the_device_lets_them() {
    use SampleMixing as M;
    let colors = Err(RenderPassError::Invalid(
        "a subpass's color attachments have one sample count",
    ));
    let one_count = Err(RenderPassError::Invalid(
        "a subpass's color and depth attachments have one sample count",
    ));
    let fewer = Err(RenderPassError::Invalid(
        "mixed samples need as many depth samples as color, or more",
    ));
    let cases = [
        ([FOUR, FOUR, FOUR], M::None, false, Ok(())),
        ([ONE, FOUR, FOUR], M::None, false, colors),
        ([ONE, FOUR, FOUR], M::Nvidia, false, colors),
        ([ONE, FOUR, FOUR], M::Nvidia, true, Ok(())),
        ([ONE, FOUR, FOUR], M::Amd, true, Ok(())),
        ([ONE, FOUR, TWO], M::Nvidia, true, fewer),
        ([ONE, FOUR, TWO], M::Amd, true, fewer),
        ([ONE, FOUR, ONE], M::Any, true, Ok(())),
        ([ONE, ONE, FOUR], M::None, false, one_count),
        ([ONE, ONE, FOUR], M::Nvidia, false, Ok(())),
        ([ONE, ONE, FOUR], M::Amd, false, Ok(())),
        ([FOUR, FOUR, ONE], M::Nvidia, false, fewer),
        ([FOUR, FOUR, ONE], M::Amd, false, fewer),
    ];
    for (samples, mixing, mixed_colors, expected) in cases {
        let checked = check_mix(samples, mixing, mixed_colors);
        assert_eq!(
            checked, expected,
            "{samples:?} with {mixing:?}, {mixed_colors}"
        );
    }
}

#[test]
fn a_subpass_counts_the_most_samples_of_its_colors() {
    for counts in [[ONE, FOUR], [FOUR, ONE]] {
        let colors = [reference(0), reference(1)];
        let subpass = SubpassDesc::colors(&colors);
        let samples = SubpassSamples::of(&subpass, &counts.map(attachment));
        assert_eq!(samples.color, Some(FOUR), "{counts:?}");
    }
}

#[test]
fn resolves_go_from_many_samples_to_one_in_the_same_format() {
    let samples = Err(RenderPassError::Invalid(
        "resolves go from several samples to one",
    ));
    let format = Err(RenderPassError::Invalid(
        "a resolve attachment has its color attachment's format",
    ));
    let unused = Err(RenderPassError::Invalid(
        "an unused color attachment has nothing to resolve",
    ));
    let bgra = AttachmentDesc {
        format: vk::Format::B8G8R8A8_UNORM,
        ..attachment(ONE)
    };
    let none = AttachmentReference::UNUSED;
    let used = (reference(0), reference(1));
    let cases = [
        (used, attachment(FOUR), attachment(ONE), Ok(())),
        (used, attachment(ONE), attachment(ONE), samples),
        (used, attachment(FOUR), attachment(FOUR), samples),
        (used, attachment(FOUR), bgra, format),
        (
            (none, reference(1)),
            attachment(FOUR),
            attachment(ONE),
            unused,
        ),
        ((reference(0), none), attachment(ONE), bgra, Ok(())),
    ];
    for (index, ((color, resolve), from, to, expected)) in cases.into_iter().enumerate() {
        let (colors, resolves) = ([color], [resolve]);
        let subpass = SubpassDesc {
            resolves: &resolves,
            ..SubpassDesc::colors(&colors)
        };
        let checked = check_subpass_samples(&subpass, &[from, to], SampleMixing::None, false);
        assert_eq!(checked, expected, "case {index}");
    }
}

#[test]
fn pipelines_match_the_samples_of_their_subpass() {
    use SampleMixing as M;
    let same = Err(RenderPassError::Invalid(
        "a subpass pipeline has its attachments' sample count",
    ));
    let depth = Err(RenderPassError::Invalid(
        "a pipeline that tests depth or stencil has their sample count",
    ));
    let color = Err(RenderPassError::Invalid(
        "a pipeline has as many samples as its color attachments, or more",
    ));
    let none = Err(RenderPassError::Invalid(
        "a subpass without attachments takes framebufferNoAttachmentsSampleCounts",
    ));
    // The pipeline's count, whether it tests depth, the subpass's color and
    // depth counts, the mixing, and what the check says.
    let cases = [
        ((FOUR, true), (Some(FOUR), Some(FOUR)), M::None, Ok(())),
        ((FOUR, true), (Some(ONE), None), M::None, same),
        ((FOUR, true), (None, Some(ONE)), M::None, same),
        ((FOUR, true), (Some(ONE), Some(FOUR)), M::Nvidia, Ok(())),
        ((TWO, true), (Some(ONE), Some(FOUR)), M::Nvidia, depth),
        ((TWO, false), (Some(ONE), Some(FOUR)), M::Nvidia, Ok(())),
        ((TWO, true), (Some(ONE), None), M::Nvidia, Ok(())),
        ((ONE, false), (Some(TWO), Some(FOUR)), M::Nvidia, color),
        ((FOUR, true), (Some(ONE), Some(FOUR)), M::Amd, Ok(())),
        ((TWO, false), (Some(ONE), Some(FOUR)), M::Amd, same),
        ((TWO, true), (Some(ONE), Some(FOUR)), M::Any, Ok(())),
        ((TWO, false), (None, None), M::None, Ok(())),
        ((FOUR, false), (None, None), M::Nvidia, none),
    ];
    for (index, ((count, tests), (color, depth_stencil), mixing, expected)) in
        cases.into_iter().enumerate()
    {
        let pipeline = PipelineSamples {
            count,
            tests_depth_stencil: tests,
        };
        let subpass = SubpassSamples {
            color,
            depth_stencil,
        };
        let checked = check_pipeline_samples(pipeline, subpass, mixing, ONE | TWO);
        assert_eq!(checked, expected, "case {index}");
    }
}

#[test]
fn an_extensions_mixing_holds_whatever_else_is_on() {
    use SampleMixing as M;
    let (any, nvidia, amd) = (
        "multisampledRenderToSingleSampled",
        "VK_NV_framebuffer_mixed_samples",
        "VK_AMD_mixed_attachment_samples",
    );
    let cases = [
        (vec![], M::None),
        (vec!["multiview"], M::None),
        (vec![amd], M::Amd),
        (vec![nvidia], M::Nvidia),
        (vec![any], M::Any),
        (vec![nvidia, any], M::Nvidia),
        (vec![any, amd], M::Amd),
        (vec![nvidia, amd], M::Amd),
    ];
    for (enabled, expected) in cases {
        let picked = M::of(|needed| enabled.contains(&needed.name()));
        assert_eq!(picked, expected, "{enabled:?}");
    }
}

#[test]
fn different_sample_counts_are_ones_the_device_lists() {
    use vk::CoverageReductionModeNV as Mode;
    let mix = |mode, depth_stencil_samples| MixedSamples {
        coverage_reduction_mode: mode,
        rasterization_samples: FOUR,
        depth_stencil_samples,
        color_samples: ONE,
    };
    // As NVIDIA's driver does, it lists only counts that differ.
    let listed = [
        mix(Mode::MERGE, Samples::empty()),
        mix(Mode::TRUNCATE, FOUR),
    ];
    let unlisted = Err(RenderPassError::Invalid(
        "the device doesn't list this mix of sample counts",
    ));
    let (merge, any) = (Some(Mode::MERGE), None);
    for (count, color, depth_stencil, mode, expected) in [
        (FOUR, Some(ONE), None, merge, Ok(())),
        (FOUR, Some(ONE), Some(FOUR), merge, unlisted),
        (FOUR, Some(ONE), Some(FOUR), any, Ok(())),
        (FOUR, Some(TWO), None, any, unlisted),
        (TWO, Some(ONE), None, any, unlisted),
        (ONE, Some(ONE), Some(FOUR), any, unlisted),
        // Counts that don't differ aren't a mix.
        (FOUR, Some(FOUR), Some(FOUR), merge, Ok(())),
        (ONE, Some(ONE), None, merge, Ok(())),
        (TWO, None, Some(TWO), merge, Ok(())),
        (TWO, None, None, merge, Ok(())),
    ] {
        let subpass = SubpassSamples {
            color,
            depth_stencil,
        };
        let checked = check_listed_mix(count, subpass, mode, &listed);
        assert_eq!(checked, expected, "{count:?} for {subpass:?}, {mode:?}");
    }
}
