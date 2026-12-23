//! Samplers, cached by description, and YCbCr conversions.

#![expect(
    unsafe_code,
    reason = "creates and destroys samplers and YCbCr conversions"
)]

mod cache;
mod desc;
mod limits;
mod swizzle_rules;
#[cfg(test)]
mod swizzle_rules_tests;
#[cfg(test)]
mod tests;
mod ycbcr;
mod ycbcr_rules;
#[cfg(test)]
mod ycbcr_rules_tests;

pub use self::cache::{Sampler, SamplerCache};
pub use self::desc::{
    check, check_ycbcr, BorderColor, SamplerDesc, SamplerError, SamplerKey, SamplerLimits,
};
pub use self::ycbcr::{YcbcrConversion, YcbcrConversionDesc};
