//! Samplers, cached by description, and YCbCr conversions.

#![expect(
    unsafe_code,
    reason = "creates and destroys samplers and YCbCr conversions"
)]

mod cache;
mod desc;
mod limits;
#[cfg(test)]
mod tests;
mod ycbcr;

pub use self::cache::{Sampler, SamplerCache};
pub use self::desc::{
    check, check_ycbcr, BorderColor, SamplerDesc, SamplerError, SamplerKey, SamplerLimits,
};
pub use self::ycbcr::{YcbcrConversion, YcbcrConversionDesc};
