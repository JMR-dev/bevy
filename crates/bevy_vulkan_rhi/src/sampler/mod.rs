//! Samplers, cached by description, and YCbCr conversions.

#[expect(unsafe_code, reason = "creates and destroys samplers")]
mod cache;
mod cubic_rules;
#[cfg(test)]
mod cubic_rules_tests;
mod desc;
#[expect(unsafe_code, reason = "queries the device's sampler limits")]
mod limits;
mod live;
#[cfg(test)]
mod live_tests;
mod swizzle_rules;
#[cfg(test)]
mod swizzle_rules_tests;
#[cfg(test)]
mod tests;
#[expect(unsafe_code, reason = "creates and destroys YCbCr conversions")]
mod ycbcr;
mod ycbcr_rules;
#[cfg(test)]
mod ycbcr_rules_tests;

pub use self::cache::{Sampler, SamplerCache};
pub use self::desc::{
    check, check_ycbcr, BorderColor, SamplerDesc, SamplerError, SamplerKey, SamplerLimits,
};
pub(crate) use self::limits::check_cubic_filter;
pub(crate) use self::live::LiveSamplers;
pub use self::ycbcr::{YcbcrConversion, YcbcrConversionDesc};
