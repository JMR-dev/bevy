//! Fragment shading rates (`VK_KHR_fragment_shading_rate`): shading
//! fewer fragments than pixels, set per pipeline, per draw, per primitive
//! or from an attachment image.

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records rate attachment clears, rendering and draws"
)]
mod device_tests;
mod rules;
#[cfg(test)]
mod rules_tests;
#[expect(unsafe_code, reason = "lists the device's fragment shading rates")]
mod support;

pub use self::rules::{
    attachment_rate, check_fragment_shading_rate, check_texel_size, FragmentShadingRate,
    ShadingRateError, ShadingRateSupport, TexelLimits,
};
pub(crate) use self::support::shading_rate_support;
pub use self::support::{
    fragment_shading_rates, shading_rate_attachment, texel_limits, SupportedShadingRate,
};
