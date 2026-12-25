//! NVIDIA's shading rate commands: binding a shading rate image, setting
//! viewport palettes and coarse sample orders, and setting enum rates.
//! ash offers them only raw.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::CoarseSampleOrderTypeNV as Order;
use ash::vk::ShadingRatePaletteEntryNV as Entry;

use super::queue_rules::GRAPHICS;
use super::viewport::{check_slots, ViewportLimits};
use super::{CommandError, CommandRecorder};
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;
use crate::image::ImageView;
use crate::shading_rate::{
    check_coarse_orders, check_enum_rate, check_palettes, check_rates_enabled, enum_rate_support,
    image_rate_support, is_rate_view, raw_orders, raw_palettes, shading_rate_support,
    CustomSampleOrder, EnumShadingRate, ShadingRateError,
};

impl CommandRecorder<'_> {
    /// Binds `view` as the shading rate image, or unbinds it with `None`.
    /// Needs `shadingRateImage`. The view must be a single-layer 2D
    /// `R8_UINT` view of an image made for shading rate use. The view is
    /// retained.
    ///
    /// # Safety
    ///
    /// The image is in `SHADING_RATE_OPTIMAL_NV` layout, its writes made
    /// visible to [`crate::barrier::Access::FragmentShadingRateAttachment`],
    /// whenever a draw reads it.
    pub unsafe fn bind_shading_rate_image(
        &mut self,
        view: Option<&Arc<ImageView>>,
    ) -> Result<(), VulkanError> {
        let bind = self
            .shading_rate_image_fns()?
            .cmd_bind_shading_rate_image_nv;
        self.require_feature(Feature::SHADING_RATE_IMAGE)?;
        if let Some(view) = view {
            self.require_own_image(view.image())?;
            check_rate_view(view)?;
            self.retain(view.clone());
        }
        let raw = view.map_or(vk::ImageView::null(), |view| view.raw());
        let layout = vk::ImageLayout::SHADING_RATE_OPTIMAL_NV;
        // SAFETY: the extension is enabled, the view checked and retained,
        // and the caller keeps the layout and visibility.
        unsafe { bind(self.raw(), raw, layout) };
        Ok(())
    }

    /// Sets each viewport's palette, from viewport `first`. Any viewport
    /// but the first needs `multiViewport`.
    pub fn set_viewport_shading_rate_palettes(
        &mut self,
        first: u32,
        palettes: &[&[Entry]],
    ) -> Result<(), VulkanError> {
        let set = self
            .shading_rate_image_fns()?
            .cmd_set_viewport_shading_rate_palette_nv;
        let device = self.device_shared();
        check_slots(first, palettes.len(), &ViewportLimits::of(device))?;
        check_palettes(palettes, &image_rate_support(device))?;
        let count = u32::try_from(palettes.len()).unwrap_or(u32::MAX);
        let raw = raw_palettes(palettes);
        // SAFETY: the extension is enabled, and `raw` holds `count`
        // checked palettes that outlive the call.
        unsafe { set(self.raw(), first, count, raw.as_ptr()) };
        self.dynamic
            .set(vk::DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV);
        Ok(())
    }

    /// Sets the order coarse fragments shade their samples in.
    pub fn set_coarse_sample_order(
        &mut self,
        order: Order,
        custom: &[CustomSampleOrder<'_>],
    ) -> Result<(), VulkanError> {
        let set = self
            .shading_rate_image_fns()?
            .cmd_set_coarse_sample_order_nv;
        check_coarse_orders(order, custom, &image_rate_support(self.device_shared()))?;
        let raw = raw_orders(custom);
        let count = u32::try_from(raw.len()).unwrap_or(u32::MAX);
        // SAFETY: the extension is enabled, and `raw` holds `count`
        // checked orders that outlive the call.
        unsafe { set(self.raw(), order, count, raw.as_ptr()) };
        self.dynamic
            .set(vk::DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV);
        Ok(())
    }

    /// Sets the enum shading rate for pipelines that leave the fragment
    /// shading rate dynamic. Vulkan's draw rules count only
    /// [`Self::set_fragment_shading_rate`] as setting that state, so call it
    /// first in each list; this then replaces its rate.
    pub fn set_fragment_shading_rate_enum(
        &mut self,
        rate: EnumShadingRate,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let device = self.device_shared();
        let fns = device
            .extension_fns
            .fragment_shading_rate_enums
            .as_ref()
            .ok_or(CommandError::NeedsExtension(
                "VK_NV_fragment_shading_rate_enums",
            ))?;
        let support = shading_rate_support(device);
        check_rates_enabled(&support)?;
        check_enum_rate(&rate, &enum_rate_support(device), &support)?;
        let set = fns.fp().cmd_set_fragment_shading_rate_enum_nv;
        // SAFETY: the extension is enabled and the rate checked; the
        // combiners outlive the call.
        unsafe { set(self.raw(), rate.rate, &rate.combiner_ops) };
        Ok(())
    }

    fn shading_rate_image_fns(
        &self,
    ) -> Result<&ash::nv::shading_rate_image::DeviceFn, CommandError> {
        self.require_queue(GRAPHICS)?;
        self.device_shared()
            .extension_fns
            .shading_rate_image
            .as_ref()
            .map(ash::nv::shading_rate_image::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_NV_shading_rate_image"))
    }
}

/// Checks `view` can be a shading rate image.
fn check_rate_view(view: &ImageView) -> Result<(), ShadingRateError> {
    let made_for_rates = view
        .usage()
        .contains(vk::ImageUsageFlags::SHADING_RATE_IMAGE_NV);
    let fits = is_rate_view(view.view_type(), view.format(), view.range().layer_count);
    if made_for_rates && fits {
        Ok(())
    } else {
        Err(ShadingRateError::Invalid(
            "a shading rate image is one 2D R8_UINT layer made for shading rate use",
        ))
    }
}
