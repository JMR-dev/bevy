//! A graphics pipeline's shading rate state: checked against the device,
//! and turned into the create infos Vulkan chains.

use alloc::vec::Vec;

use ash::vk;

use super::graphics_check::GraphicsLimits;
use super::{GraphicsState, PipelineError};
use crate::shading_rate::{
    check_enum_rate, check_fragment_shading_rate, check_image_state, raw_orders, raw_palettes,
};

/// Checks the fragment size or enum rate, and the shading rate image
/// state, of `state`.
pub(super) fn check_shading_rates(
    state: &GraphicsState<'_>,
    limits: &GraphicsLimits,
) -> Result<(), PipelineError> {
    if let Some(rate) = &state.shading_rate {
        check_fragment_shading_rate(rate, &limits.shading_rate)?;
    }
    if let Some(rate) = &state.shading_rate_enum {
        if state.shading_rate.is_some() {
            return Err(PipelineError::Invalid(
                "a pipeline sets its shading rate by size or by enum, not both",
            ));
        }
        check_enum_rate(rate, &limits.enum_rates, &limits.shading_rate)?;
    }
    if let Some(image) = &state.shading_rate_image {
        check_image_state(
            image,
            state.viewport_count,
            state.dynamic_states,
            &limits.image_rates,
        )?;
    }
    Ok(())
}

/// The coarse sample order, and the palettes and custom orders the shading
/// rate image infos point at.
pub(super) struct RateArrays<'a> {
    palettes: Vec<vk::ShadingRatePaletteNV<'a>>,
    order_type: vk::CoarseSampleOrderTypeNV,
    orders: Vec<vk::CoarseSampleOrderCustomNV<'a>>,
}

/// What dynamic palettes stand on until recording sets them.
const PLACEHOLDER_PALETTE: &[vk::ShadingRatePaletteEntryNV] =
    &[vk::ShadingRatePaletteEntryNV::TYPE_1_INVOCATION_PER_PIXEL];

impl<'a> RateArrays<'a> {
    pub fn new(state: &GraphicsState<'a>) -> Self {
        let Some(image) = state.shading_rate_image else {
            return Self {
                palettes: Vec::new(),
                order_type: vk::CoarseSampleOrderTypeNV::DEFAULT,
                orders: Vec::new(),
            };
        };
        let dynamic_palettes = state
            .dynamic_states
            .contains(&vk::DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV);
        // Vulkan ignores dynamic palettes but wants one per viewport, and a
        // null array crashed the NVIDIA run, so they must be real.
        let palettes = if dynamic_palettes {
            let placeholders = (0..state.viewport_count).map(|_| PLACEHOLDER_PALETTE);
            raw_palettes(&placeholders.collect::<Vec<_>>())
        } else {
            raw_palettes(image.palettes)
        };
        let dynamic_order = state
            .dynamic_states
            .contains(&vk::DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV);
        // The order's rules hold even while it is dynamic, and nothing
        // checked the one given then.
        let (order_type, orders) = if dynamic_order {
            (vk::CoarseSampleOrderTypeNV::DEFAULT, Vec::new())
        } else {
            (image.coarse_order, raw_orders(image.custom_orders))
        };
        Self {
            palettes,
            order_type,
            orders,
        }
    }
}

/// The shading rate create infos `state` asks for: the first two chain
/// onto the pipeline, the last two onto its viewport state.
pub(super) struct RateInfos<'a> {
    pub fragment: Option<vk::PipelineFragmentShadingRateStateCreateInfoKHR<'static>>,
    pub enums: Option<vk::PipelineFragmentShadingRateEnumStateCreateInfoNV<'static>>,
    pub image: Option<vk::PipelineViewportShadingRateImageStateCreateInfoNV<'a>>,
    pub coarse: Option<vk::PipelineViewportCoarseSampleOrderStateCreateInfoNV<'a>>,
}

impl<'a> RateInfos<'a> {
    pub fn new(state: &GraphicsState<'_>, arrays: &'a RateArrays<'a>) -> Self {
        let fragment = state.shading_rate.map(|rate| {
            vk::PipelineFragmentShadingRateStateCreateInfoKHR::default()
                .fragment_size(rate.fragment_size)
                .combiner_ops(rate.combiner_ops)
        });
        let enums = state.shading_rate_enum.map(|rate| {
            vk::PipelineFragmentShadingRateEnumStateCreateInfoNV::default()
                .shading_rate_type(vk::FragmentShadingRateTypeNV::ENUMS)
                .shading_rate(rate.rate)
                .combiner_ops(rate.combiner_ops)
        });
        let image = state.shading_rate_image.map(|image| {
            vk::PipelineViewportShadingRateImageStateCreateInfoNV::default()
                .shading_rate_image_enable(image.enable)
                .shading_rate_palettes(&arrays.palettes)
        });
        let coarse = state.shading_rate_image.map(|_| {
            vk::PipelineViewportCoarseSampleOrderStateCreateInfoNV::default()
                .sample_order_type(arrays.order_type)
                .custom_sample_orders(&arrays.orders)
        });
        Self {
            fragment,
            enums,
            image,
            coarse,
        }
    }
}

/// `info` with the fragment size or enum rate chained.
pub(super) fn chain_pipeline_rates<'a>(
    mut info: vk::GraphicsPipelineCreateInfo<'a>,
    fragment: Option<&'a mut vk::PipelineFragmentShadingRateStateCreateInfoKHR<'static>>,
    enums: Option<&'a mut vk::PipelineFragmentShadingRateEnumStateCreateInfoNV<'static>>,
) -> vk::GraphicsPipelineCreateInfo<'a> {
    if let Some(fragment) = fragment {
        info = info.push_next(fragment);
    }
    if let Some(enums) = enums {
        info = info.push_next(enums);
    }
    info
}

/// `viewport` with the shading rate image and coarse order chained.
pub(super) fn chain_viewport_rates<'a>(
    mut viewport: vk::PipelineViewportStateCreateInfo<'a>,
    image: Option<&'a mut vk::PipelineViewportShadingRateImageStateCreateInfoNV<'_>>,
    coarse: Option<&'a mut vk::PipelineViewportCoarseSampleOrderStateCreateInfoNV<'_>>,
) -> vk::PipelineViewportStateCreateInfo<'a> {
    if let Some(image) = image {
        viewport = viewport.push_next(image);
    }
    if let Some(coarse) = coarse {
        viewport = viewport.push_next(coarse);
    }
    viewport
}
