//! Fragment shading rates (`VK_KHR_fragment_shading_rate`): shading
//! fewer fragments than pixels, set per pipeline, per draw, per primitive
//! or from an attachment image. NVIDIA's extensions add a shading rate
//! image read through palettes (`VK_NV_shading_rate_image`) and enum
//! rates that supersample or skip fragments
//! (`VK_NV_fragment_shading_rate_enums`).

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records rate attachment clears, rendering and draws"
)]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records rate image clears, binds and draws")]
mod nv_device_tests;
mod nv_image;
mod nv_rules;
#[cfg(test)]
mod nv_rules_tests;
mod nv_support;
mod rules;
#[cfg(test)]
mod rules_tests;
#[expect(unsafe_code, reason = "lists the device's fragment shading rates")]
mod support;

pub use self::nv_image::{check_image_state, ShadingRateImageState};
pub(crate) use self::nv_image::{raw_orders, raw_palettes};
pub(crate) use self::nv_rules::is_rate_view;
pub use self::nv_rules::{
    check_coarse_orders, check_enum_rate, check_palettes, CustomSampleOrder, EnumRateSupport,
    EnumShadingRate, ImageRateSupport,
};
pub use self::nv_support::shading_rate_texel_size;
pub(crate) use self::nv_support::{enum_rate_support, image_rate_support};
pub(crate) use self::rules::check_rates_enabled;
pub use self::rules::{
    attachment_rate, check_fragment_shading_rate, check_texel_size, FragmentShadingRate,
    ShadingRateError, ShadingRateSupport, TexelLimits,
};
pub(crate) use self::support::shading_rate_support;
pub use self::support::{
    fragment_shading_rates, shading_rate_attachment, texel_limits, SupportedShadingRate,
};
