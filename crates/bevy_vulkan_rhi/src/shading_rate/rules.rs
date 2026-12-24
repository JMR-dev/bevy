//! Fragment shading rate rules (`VK_KHR_fragment_shading_rate`): fragment
//! sizes, combiner ops, attachment texel sizes and attachment values. No
//! Vulkan calls.

use ash::vk;
use ash::vk::FragmentShadingRateCombinerOpKHR as Op;

use crate::pipeline::PipelineError;

/// Fragment shading rate misuse caught before Vulkan sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ShadingRateError {
    /// A feature the rate needs is off.
    #[error("fragment shading rates need `{0}` enabled")]
    NotEnabled(&'static str),
    /// The device lacks a capability the rate needs.
    #[error("the device lacks `{0}`")]
    Unsupported(&'static str),
    /// The rate breaks one of Vulkan's rules.
    #[error("invalid fragment shading rate: {0}")]
    Invalid(&'static str),
}

impl From<ShadingRateError> for PipelineError {
    fn from(error: ShadingRateError) -> Self {
        match error {
            ShadingRateError::NotEnabled(feature) => Self::FeatureNotEnabled(feature),
            ShadingRateError::Unsupported(what) | ShadingRateError::Invalid(what) => {
                Self::Invalid(what)
            }
        }
    }
}

/// A fragment size and how it combines with the primitive's rate, then
/// the attachment's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragmentShadingRate {
    /// Pixels one fragment covers: 1, 2 or 4 a side.
    pub fragment_size: vk::Extent2D,
    /// How the primitive's rate, then the attachment's, combine with it.
    pub combiner_ops: [Op; 2],
}

impl FragmentShadingRate {
    /// Fragments of `width` × `height` pixels, kept whatever primitives
    /// or attachments say.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            fragment_size: vk::Extent2D { width, height },
            combiner_ops: [Op::KEEP; 2],
        }
    }
}

impl Default for FragmentShadingRate {
    /// One fragment per pixel.
    fn default() -> Self {
        Self::new(1, 1)
    }
}

/// What the device enables and supports of fragment shading rates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShadingRateSupport {
    /// `pipelineFragmentShadingRate`.
    pub pipeline: bool,
    /// `primitiveFragmentShadingRate`.
    pub primitive: bool,
    /// `attachmentFragmentShadingRate`.
    pub attachment: bool,
    /// The `fragmentShadingRateNonTrivialCombinerOps` property.
    pub non_trivial_combiners: bool,
}

/// The device's limits on a shading rate attachment's texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexelLimits {
    /// `minFragmentShadingRateAttachmentTexelSize`.
    pub min: vk::Extent2D,
    /// `maxFragmentShadingRateAttachmentTexelSize`.
    pub max: vk::Extent2D,
    /// `maxFragmentShadingRateAttachmentTexelSizeAspectRatio`.
    pub max_aspect_ratio: u32,
}

/// Checks a list may set a rate at all, even one fragment per pixel: that
/// takes any one of the shading rate features.
pub(crate) fn check_rates_enabled(support: &ShadingRateSupport) -> Result<(), ShadingRateError> {
    if support.pipeline || support.primitive || support.attachment {
        Ok(())
    } else {
        Err(ShadingRateError::NotEnabled(
            "pipelineFragmentShadingRate, primitiveFragmentShadingRate \
             or attachmentFragmentShadingRate",
        ))
    }
}

/// Checks `rate` uses only what `support` allows.
pub fn check_fragment_shading_rate(
    rate: &FragmentShadingRate,
    support: &ShadingRateSupport,
) -> Result<(), ShadingRateError> {
    let size = rate.fragment_size;
    if !is_fragment_side(size.width) || !is_fragment_side(size.height) {
        return Err(ShadingRateError::Invalid(
            "fragment sizes are 1, 2 or 4 pixels a side",
        ));
    }
    if (size.width, size.height) != (1, 1) && !support.pipeline {
        return Err(ShadingRateError::NotEnabled("pipelineFragmentShadingRate"));
    }
    let [primitive, attachment] = rate.combiner_ops;
    check_combiner(
        primitive,
        support.primitive,
        "primitiveFragmentShadingRate",
        support,
    )?;
    check_combiner(
        attachment,
        support.attachment,
        "attachmentFragmentShadingRate",
        support,
    )
}

/// Checks one combiner op is known, and the rate it combines in, and any
/// combining beyond keeping or replacing, are available.
pub(super) fn check_combiner(
    op: Op,
    rate_enabled: bool,
    rate_feature: &'static str,
    support: &ShadingRateSupport,
) -> Result<(), ShadingRateError> {
    if !(Op::KEEP.as_raw()..=Op::MUL.as_raw()).contains(&op.as_raw()) {
        return Err(ShadingRateError::Invalid("unknown combiner op"));
    }
    if op != Op::KEEP && !rate_enabled {
        return Err(ShadingRateError::NotEnabled(rate_feature));
    }
    let trivial = op == Op::KEEP || op == Op::REPLACE;
    if !trivial && !support.non_trivial_combiners {
        return Err(ShadingRateError::Unsupported(
            "fragmentShadingRateNonTrivialCombinerOps",
        ));
    }
    Ok(())
}

/// Checks a shading rate attachment's texels are powers of two within
/// `limits`, and no more elongated than they allow.
pub fn check_texel_size(texel: vk::Extent2D, limits: &TexelLimits) -> Result<(), ShadingRateError> {
    let (width, height) = (texel.width, texel.height);
    if !width.is_power_of_two() || !height.is_power_of_two() {
        return Err(ShadingRateError::Invalid(
            "attachment texels are powers of two a side",
        ));
    }
    let within = |value: u32, min: u32, max: u32| (min..=max).contains(&value);
    if !within(width, limits.min.width, limits.max.width)
        || !within(height, limits.min.height, limits.max.height)
    {
        return Err(ShadingRateError::Invalid(
            "attachment texels are within the device's sizes",
        ));
    }
    if width.max(height) / width.min(height) > limits.max_aspect_ratio {
        return Err(ShadingRateError::Invalid(
            "attachment texels are within the device's aspect ratio",
        ));
    }
    Ok(())
}

/// The value a shading rate attachment holds for fragments of `width` ×
/// `height` pixels: each side's log2, width in bits 2 and 3.
pub fn attachment_rate(width: u32, height: u32) -> Result<u8, ShadingRateError> {
    if !is_fragment_side(width) || !is_fragment_side(height) {
        return Err(ShadingRateError::Invalid(
            "fragment sizes are 1, 2 or 4 pixels a side",
        ));
    }
    // Both logs are at most 2, so the packed value fits in four bits.
    let packed = (width.ilog2() << 2) | height.ilog2();
    Ok(u8::try_from(packed).unwrap_or(u8::MAX))
}

fn is_fragment_side(pixels: u32) -> bool {
    matches!(pixels, 1 | 2 | 4)
}
