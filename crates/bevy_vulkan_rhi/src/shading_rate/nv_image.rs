//! A pipeline's shading rate image state (`VK_NV_shading_rate_image`):
//! whether a bound image picks rates, the palette each viewport picks
//! them from, and the coarse sample order. No Vulkan calls.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::CoarseSampleOrderTypeNV as Order;
use ash::vk::ShadingRatePaletteEntryNV as Entry;

use super::nv_rules::{check_coarse_orders, check_palettes, CustomSampleOrder, ImageRateSupport};
use super::rules::ShadingRateError;

/// How a pipeline uses a shading rate image.
#[derive(Clone, Copy, Debug)]
pub struct ShadingRateImageState<'a> {
    /// Whether the bound shading rate image picks the rates.
    pub enable: bool,
    /// One palette per viewport, unless the palettes are dynamic. None
    /// will do while the image is off.
    pub palettes: &'a [&'a [Entry]],
    /// The order coarse fragments shade their samples in, unless dynamic.
    pub coarse_order: Order,
    /// The orders for [`Order::CUSTOM`].
    pub custom_orders: &'a [CustomSampleOrder<'a>],
}

impl ShadingRateImageState<'_> {
    /// The image on, with no palettes yet and the default sample order.
    pub fn enabled() -> Self {
        Self {
            enable: true,
            palettes: &[],
            coarse_order: Order::DEFAULT,
            custom_orders: &[],
        }
    }
}

/// Checks `state` for a pipeline of `viewport_count` viewports whose
/// `dynamic` states may leave the palettes or sample order to recording.
pub fn check_image_state(
    state: &ShadingRateImageState<'_>,
    viewport_count: u32,
    dynamic: &[vk::DynamicState],
    support: &ImageRateSupport,
) -> Result<(), ShadingRateError> {
    if state.enable && !support.shading_rate_image {
        return Err(ShadingRateError::NotEnabled("shadingRateImage"));
    }
    if !dynamic.contains(&vk::DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV) {
        let count = u32::try_from(state.palettes.len()).unwrap_or(u32::MAX);
        // Vulkan reads the palettes given even while the image is off.
        if (state.enable || count > 0) && count != viewport_count {
            return Err(ShadingRateError::Invalid(
                "a shading rate image has a palette per viewport, or none while disabled",
            ));
        }
        if !state.palettes.is_empty() {
            check_palettes(state.palettes, support)?;
        }
    }
    if !dynamic.contains(&vk::DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV) {
        check_coarse_orders(state.coarse_order, state.custom_orders, support)?;
    }
    Ok(())
}

/// Vulkan's palettes, pointing into `palettes`.
pub(crate) fn raw_palettes<'a>(palettes: &[&'a [Entry]]) -> Vec<vk::ShadingRatePaletteNV<'a>> {
    palettes
        .iter()
        .map(|entries| vk::ShadingRatePaletteNV::default().shading_rate_palette_entries(entries))
        .collect()
}

/// Vulkan's custom sample orders, pointing into `orders`' locations.
pub(crate) fn raw_orders<'a>(
    orders: &[CustomSampleOrder<'a>],
) -> Vec<vk::CoarseSampleOrderCustomNV<'a>> {
    orders
        .iter()
        .map(|order| {
            vk::CoarseSampleOrderCustomNV::default()
                .shading_rate(order.shading_rate)
                .sample_count(order.sample_count)
                .sample_locations(order.locations)
        })
        .collect()
}
