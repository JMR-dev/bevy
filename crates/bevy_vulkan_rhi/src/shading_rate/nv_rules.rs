//! Rules for NVIDIA's shading rates: palettes and coarse sample orders
//! for a shading rate image (`VK_NV_shading_rate_image`), and enum rates
//! that add supersampling and skipping fragments
//! (`VK_NV_fragment_shading_rate_enums`). No Vulkan calls.

use alloc::collections::BTreeSet;

use ash::vk;
use ash::vk::CoarseSampleOrderTypeNV as Order;
use ash::vk::FragmentShadingRateCombinerOpKHR as Op;
use ash::vk::FragmentShadingRateNV as Rate;
use ash::vk::ShadingRatePaletteEntryNV as Entry;

use super::rules::{check_combiner, ShadingRateError, ShadingRateSupport};

/// What the device enables and supports of shading rate images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageRateSupport {
    /// `shadingRateImage`.
    pub shading_rate_image: bool,
    /// `shadingRateCoarseSampleOrder`.
    pub coarse_sample_order: bool,
    /// `shadingRatePaletteSize`.
    pub palette_size: u32,
    /// `shadingRateMaxCoarseSamples`.
    pub max_coarse_samples: u32,
}

/// What the device enables and supports of enum shading rates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnumRateSupport {
    /// `fragmentShadingRateEnums`.
    pub enums: bool,
    /// `supersampleFragmentShadingRates`.
    pub supersample: bool,
    /// `noInvocationFragmentShadingRates`.
    pub no_invocations: bool,
    /// `maxFragmentShadingRateInvocationCount`.
    pub max_invocations: vk::SampleCountFlags,
}

/// An enum shading rate, which can also shade a pixel several times or
/// not at all, and how it combines with the primitive's rate, then the
/// attachment's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumShadingRate {
    /// The rate.
    pub rate: Rate,
    /// How the primitive's rate, then the attachment's, combine with it.
    pub combiner_ops: [Op; 2],
}

impl EnumShadingRate {
    /// `rate`, kept whatever primitives or attachments say.
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            combiner_ops: [Op::KEEP; 2],
        }
    }
}

/// A custom order for the samples of one coarse fragment size and
/// sample count.
#[derive(Clone, Copy, Debug)]
pub struct CustomSampleOrder<'a> {
    /// The coarse rate the order is for.
    pub shading_rate: Entry,
    /// The sample count the order is for.
    pub sample_count: u32,
    /// Every sample of the fragment, in the order to shade them.
    pub locations: &'a [vk::CoarseSampleLocationNV],
}

/// Whether a view of this shape can be a shading rate image: one 2D
/// `R8_UINT` layer.
pub(crate) fn is_rate_view(
    view_type: vk::ImageViewType,
    format: vk::Format,
    layer_count: u32,
) -> bool {
    use vk::ImageViewType as View;
    matches!(view_type, View::TYPE_2D | View::TYPE_2D_ARRAY)
        && format == vk::Format::R8_UINT
        && layer_count == 1
}

/// Checks each viewport's palette holds 1 to `palette_size` known
/// entries.
pub fn check_palettes(
    palettes: &[&[Entry]],
    support: &ImageRateSupport,
) -> Result<(), ShadingRateError> {
    if !support.shading_rate_image {
        return Err(ShadingRateError::NotEnabled("shadingRateImage"));
    }
    let known = Entry::NO_INVOCATIONS.as_raw()..=Entry::TYPE_1_INVOCATION_PER_4X4_PIXELS.as_raw();
    for palette in palettes {
        let count = u32::try_from(palette.len()).unwrap_or(u32::MAX);
        if count == 0 || count > support.palette_size {
            return Err(ShadingRateError::Invalid(
                "a palette holds 1 to shadingRatePaletteSize entries",
            ));
        }
        if !palette.iter().all(|entry| known.contains(&entry.as_raw())) {
            return Err(ShadingRateError::Invalid("unknown palette entry"));
        }
    }
    Ok(())
}

/// Checks a coarse sample order: anything but the default needs
/// `shadingRateCoarseSampleOrder`, and `custom` orders come only with the
/// custom type, each naming every sample of a coarse fragment once.
pub fn check_coarse_orders(
    order: Order,
    custom: &[CustomSampleOrder<'_>],
    support: &ImageRateSupport,
) -> Result<(), ShadingRateError> {
    if order != Order::DEFAULT && !support.coarse_sample_order {
        return Err(ShadingRateError::NotEnabled("shadingRateCoarseSampleOrder"));
    }
    if order != Order::CUSTOM && !custom.is_empty() {
        return Err(ShadingRateError::Invalid(
            "custom sample orders come with the custom order type",
        ));
    }
    let mut seen = BTreeSet::new();
    for one in custom {
        if !seen.insert((one.shading_rate.as_raw(), one.sample_count)) {
            return Err(ShadingRateError::Invalid(
                "each rate and sample count has one custom order",
            ));
        }
        check_custom_order(one, support)?;
    }
    Ok(())
}

fn check_custom_order(
    order: &CustomSampleOrder<'_>,
    support: &ImageRateSupport,
) -> Result<(), ShadingRateError> {
    let (width, height) = coarse_size(order.shading_rate).ok_or(ShadingRateError::Invalid(
        "custom orders are for rates of more than one pixel per fragment",
    ))?;
    let samples = order.sample_count;
    if !matches!(samples, 1 | 2 | 4 | 8 | 16) {
        return Err(ShadingRateError::Invalid(
            "custom orders are for 1, 2, 4, 8 or 16 samples",
        ));
    }
    let locations = order.locations;
    let expected = width * height * samples;
    if u32::try_from(locations.len()) != Ok(expected) || expected > support.max_coarse_samples {
        return Err(ShadingRateError::Invalid(
            "a custom order names every sample of the fragment, up to shadingRateMaxCoarseSamples",
        ));
    }
    let mut seen = BTreeSet::new();
    for location in locations {
        let inside =
            location.pixel_x < width && location.pixel_y < height && location.sample < samples;
        if !inside || !seen.insert((location.pixel_x, location.pixel_y, location.sample)) {
            return Err(ShadingRateError::Invalid(
                "a custom order names each sample of the fragment once",
            ));
        }
    }
    Ok(())
}

/// The pixels a palette entry's fragment covers, when it covers more
/// than one.
fn coarse_size(entry: Entry) -> Option<(u32, u32)> {
    match entry {
        Entry::TYPE_1_INVOCATION_PER_2X1_PIXELS => Some((2, 1)),
        Entry::TYPE_1_INVOCATION_PER_1X2_PIXELS => Some((1, 2)),
        Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS => Some((2, 2)),
        Entry::TYPE_1_INVOCATION_PER_4X2_PIXELS => Some((4, 2)),
        Entry::TYPE_1_INVOCATION_PER_2X4_PIXELS => Some((2, 4)),
        Entry::TYPE_1_INVOCATION_PER_4X4_PIXELS => Some((4, 4)),
        _ => None,
    }
}

/// Checks an enum rate uses only what the device enables and supports.
pub fn check_enum_rate(
    rate: &EnumShadingRate,
    enums: &EnumRateSupport,
    support: &ShadingRateSupport,
) -> Result<(), ShadingRateError> {
    if !enums.enums {
        return Err(ShadingRateError::NotEnabled("fragmentShadingRateEnums"));
    }
    check_enum_value(rate.rate, enums, support)?;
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

/// The invocations per pixel of the supersampling rates.
const SUPERSAMPLE: [(Rate, vk::SampleCountFlags); 4] = [
    (
        Rate::TYPE_2_INVOCATIONS_PER_PIXEL,
        vk::SampleCountFlags::TYPE_2,
    ),
    (
        Rate::TYPE_4_INVOCATIONS_PER_PIXEL,
        vk::SampleCountFlags::TYPE_4,
    ),
    (
        Rate::TYPE_8_INVOCATIONS_PER_PIXEL,
        vk::SampleCountFlags::TYPE_8,
    ),
    (
        Rate::TYPE_16_INVOCATIONS_PER_PIXEL,
        vk::SampleCountFlags::TYPE_16,
    ),
];

/// The rates of one invocation for several pixels.
const COARSE: [Rate; 6] = [
    Rate::TYPE_1_INVOCATION_PER_1X2_PIXELS,
    Rate::TYPE_1_INVOCATION_PER_2X1_PIXELS,
    Rate::TYPE_1_INVOCATION_PER_2X2_PIXELS,
    Rate::TYPE_1_INVOCATION_PER_2X4_PIXELS,
    Rate::TYPE_1_INVOCATION_PER_4X2_PIXELS,
    Rate::TYPE_1_INVOCATION_PER_4X4_PIXELS,
];

/// Checks the rate alone. Any but one invocation per pixel needs
/// `pipelineFragmentShadingRate`, some more besides.
fn check_enum_value(
    rate: Rate,
    enums: &EnumRateSupport,
    support: &ShadingRateSupport,
) -> Result<(), ShadingRateError> {
    if rate == Rate::TYPE_1_INVOCATION_PER_PIXEL {
        return Ok(());
    }
    let supersample = SUPERSAMPLE.iter().find(|(known, _)| *known == rate);
    let skips = rate == Rate::NO_INVOCATIONS;
    if supersample.is_none() && !skips && !COARSE.contains(&rate) {
        return Err(ShadingRateError::Invalid("unknown enum shading rate"));
    }
    require(support.pipeline, "pipelineFragmentShadingRate")?;
    require(
        enums.no_invocations || !skips,
        "noInvocationFragmentShadingRates",
    )?;
    let Some(&(_, invocations)) = supersample else {
        return Ok(());
    };
    require(enums.supersample, "supersampleFragmentShadingRates")?;
    if invocations.as_raw() > enums.max_invocations.as_raw() {
        return Err(ShadingRateError::Unsupported(
            "maxFragmentShadingRateInvocationCount",
        ));
    }
    Ok(())
}

fn require(enabled: bool, feature: &'static str) -> Result<(), ShadingRateError> {
    if enabled {
        Ok(())
    } else {
        Err(ShadingRateError::NotEnabled(feature))
    }
}
