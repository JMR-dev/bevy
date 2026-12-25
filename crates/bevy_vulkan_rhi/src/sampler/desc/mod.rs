//! Sampler descriptions, the keys they are cached by, and the checks they
//! must pass, kept free of Vulkan calls so they can be unit tested.

use ash::vk;
use ash::vk::Handle;

use crate::capabilities::format_info::{format_info, Integers};
use crate::image::aspects;

/// The color outside the image for `CLAMP_TO_BORDER`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderColor {
    /// One of Vulkan's fixed colors, so not a custom one.
    Standard(vk::BorderColor),
    /// Any float color, with `VK_EXT_custom_border_color`, for formats
    /// shaders read as floats.
    CustomFloat {
        /// Red, green, blue and alpha.
        color: [f32; 4],
        /// The format of the images sampled; `UNDEFINED` with
        /// `customBorderColorWithoutFormat`.
        format: vk::Format,
    },
    /// Any integer color, with `VK_EXT_custom_border_color`, for formats
    /// shaders read as integers.
    CustomInt {
        /// Red, green, blue and alpha.
        color: [i32; 4],
        /// As for [`BorderColor::CustomFloat`].
        format: vk::Format,
    },
}

impl BorderColor {
    /// The format a custom color is given for, or `None` for a standard color.
    pub fn format(&self) -> Option<vk::Format> {
        match *self {
            Self::Standard(_) => None,
            Self::CustomFloat { format, .. } | Self::CustomInt { format, .. } => Some(format),
        }
    }

    /// Whether a custom color is integers just when its format is. Depth and
    /// stencil formats take either, and so does a format ash doesn't know.
    fn fits_its_format(&self) -> bool {
        let is_color = |format: &vk::Format| aspects(*format) == vk::ImageAspectFlags::COLOR;
        let integers = matches!(self, Self::CustomInt { .. });
        self.format()
            .filter(|&format| format != vk::Format::UNDEFINED)
            .filter(is_color)
            .and_then(format_info)
            .is_none_or(|info| integers == (info.integers != Integers::None))
    }
}

/// Everything that defines a sampler, except a YCbCr conversion, which
/// [`super::SamplerCache::get_ycbcr`] takes separately.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerDesc {
    /// Filter when magnifying.
    pub mag_filter: vk::Filter,
    /// Filter when minifying.
    pub min_filter: vk::Filter,
    /// Filter between mip levels.
    pub mipmap_mode: vk::SamplerMipmapMode,
    /// Addressing for U, V and W.
    pub address_modes: [vk::SamplerAddressMode; 3],
    /// Bias added to the computed level of detail.
    pub mip_lod_bias: f32,
    /// Anisotropic filtering amount, with the `samplerAnisotropy` feature.
    pub max_anisotropy: Option<f32>,
    /// Depth comparison, for shadow samplers.
    pub compare: Option<vk::CompareOp>,
    /// Lowest level of detail.
    pub min_lod: f32,
    /// Highest level of detail.
    pub max_lod: f32,
    /// Color outside the image.
    pub border: BorderColor,
    /// Texel coordinates instead of normalized ones.
    pub unnormalized_coordinates: bool,
    /// Min or max filtering, with the `samplerFilterMinmax` feature.
    pub reduction: Option<vk::SamplerReductionMode>,
}

impl Default for SamplerDesc {
    /// Vulkan's defaults: nearest filtering, repeat, all mip levels.
    fn default() -> Self {
        Self {
            mag_filter: vk::Filter::NEAREST,
            min_filter: vk::Filter::NEAREST,
            mipmap_mode: vk::SamplerMipmapMode::NEAREST,
            address_modes: [vk::SamplerAddressMode::REPEAT; 3],
            mip_lod_bias: 0.0,
            max_anisotropy: None,
            compare: None,
            min_lod: 0.0,
            max_lod: vk::LOD_CLAMP_NONE,
            border: BorderColor::Standard(vk::BorderColor::FLOAT_TRANSPARENT_BLACK),
            unnormalized_coordinates: false,
            reduction: None,
        }
    }
}

impl SamplerDesc {
    /// Whether it clamps averages to the range of the texels in them.
    fn clamps_to_range(&self) -> bool {
        self.reduction == Some(vk::SamplerReductionMode::WEIGHTED_AVERAGE_RANGECLAMP_QCOM)
    }

    /// Whether it does more than average texels: takes the least or greatest,
    /// or clamps averages to their range. Vulkan has one set of rules for both.
    pub(super) fn takes_min_or_max(&self) -> bool {
        self.reduction
            .is_some_and(|mode| mode != vk::SamplerReductionMode::WEIGHTED_AVERAGE)
    }

    /// Whether each enum holds a value samplers can have, on some device.
    fn holds_known_values(&self) -> bool {
        use vk::{BorderColor as Border, CompareOp, Filter, SamplerAddressMode as Address};
        use vk::{SamplerMipmapMode as Mipmap, SamplerReductionMode as Reduction};
        let filters = [Filter::NEAREST, Filter::LINEAR, Filter::CUBIC_EXT];
        let addresses = Address::REPEAT..=Address::MIRROR_CLAMP_TO_EDGE;
        let compares = CompareOp::NEVER..=CompareOp::ALWAYS;
        let reductions = Reduction::WEIGHTED_AVERAGE..=Reduction::MAX;
        let colors = Border::FLOAT_TRANSPARENT_BLACK..=Border::INT_OPAQUE_WHITE;
        let known_border = match self.border {
            BorderColor::Standard(color) => colors.contains(&color),
            BorderColor::CustomFloat { .. } | BorderColor::CustomInt { .. } => true,
        };
        known_border
            && filters.contains(&self.mag_filter)
            && filters.contains(&self.min_filter)
            && (Mipmap::NEAREST..=Mipmap::LINEAR).contains(&self.mipmap_mode)
            && self
                .address_modes
                .iter()
                .all(|mode| addresses.contains(mode))
            && self.compare.is_none_or(|op| compares.contains(&op))
            && self
                .reduction
                .is_none_or(|mode| reductions.contains(&mode) || self.clamps_to_range())
    }

    /// Trilinear filtering with repeat.
    pub fn linear() -> Self {
        Self {
            mag_filter: vk::Filter::LINEAR,
            min_filter: vk::Filter::LINEAR,
            mipmap_mode: vk::SamplerMipmapMode::LINEAR,
            ..Self::default()
        }
    }
}

/// A hashable form of a [`SamplerDesc`]: floats by their bits, plus the YCbCr
/// conversion handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SamplerKey {
    filters: [i32; 3],
    address_modes: [i32; 3],
    floats: [u32; 4],
    anisotropy: Option<u32>,
    compare: Option<i32>,
    border: (i32, [u32; 4], i32),
    unnormalized: bool,
    reduction: Option<i32>,
    ycbcr: u64,
}

impl SamplerKey {
    /// The key of `desc` without a YCbCr conversion.
    pub fn new(desc: &SamplerDesc) -> Self {
        Self::with_ycbcr(desc, vk::SamplerYcbcrConversion::null())
    }

    /// The key of `desc` with `ycbcr`.
    pub fn with_ycbcr(desc: &SamplerDesc, ycbcr: vk::SamplerYcbcrConversion) -> Self {
        let border = match desc.border {
            BorderColor::Standard(color) => (color.as_raw(), [0; 4], 0),
            BorderColor::CustomFloat { color, format } => (
                vk::BorderColor::FLOAT_CUSTOM_EXT.as_raw(),
                color.map(f32::to_bits),
                format.as_raw(),
            ),
            BorderColor::CustomInt { color, format } => (
                vk::BorderColor::INT_CUSTOM_EXT.as_raw(),
                color.map(i32::cast_unsigned),
                format.as_raw(),
            ),
        };
        Self {
            filters: [
                desc.mag_filter.as_raw(),
                desc.min_filter.as_raw(),
                desc.mipmap_mode.as_raw(),
            ],
            address_modes: desc.address_modes.map(vk::SamplerAddressMode::as_raw),
            floats: [desc.mip_lod_bias, desc.min_lod, desc.max_lod, 0.0].map(f32::to_bits),
            anisotropy: desc.max_anisotropy.map(f32::to_bits),
            compare: desc.compare.map(vk::CompareOp::as_raw),
            border,
            unnormalized: desc.unnormalized_coordinates,
            reduction: desc.reduction.map(vk::SamplerReductionMode::as_raw),
            ycbcr: ycbcr.as_raw(),
        }
    }
}

/// The device limits and enabled features samplers are checked against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerLimits {
    /// `maxSamplerAnisotropy`.
    pub max_anisotropy: f32,
    /// `maxSamplerLodBias`.
    pub max_lod_bias: f32,
    /// Whether `samplerAnisotropy` is enabled.
    pub anisotropy: bool,
    /// Whether `samplerFilterMinmax` is enabled.
    pub filter_minmax: bool,
    /// Whether `cubicRangeClamp` is enabled, from `VK_QCOM_filter_cubic_clamp`.
    pub cubic_range_clamp: bool,
    /// Whether `customBorderColors` is enabled.
    pub custom_border_colors: bool,
    /// Whether `customBorderColorWithoutFormat` is enabled.
    pub border_color_without_format: bool,
    /// Whether `samplerMirrorClampToEdge` is enabled.
    pub mirror_clamp_to_edge: bool,
}

/// Why a sampler can't be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SamplerError {
    /// The description needs a feature the device didn't enable.
    #[error("the sampler needs the {0} feature")]
    FeatureNotEnabled(&'static str),
    /// The description breaks a rule of the spec.
    #[error("invalid sampler: {0}")]
    Invalid(&'static str),
    /// The device's sampler limit is reached and every cached sampler is in use.
    #[error("all {0} samplers the device allows are in use")]
    LimitReached(u32),
}

/// Checks `desc` against the spec's rules and the device's limits.
/// [`super::SamplerCache`] also refuses cubic filters without an extension
/// that has them.
pub fn check(desc: &SamplerDesc, limits: &SamplerLimits) -> Result<(), SamplerError> {
    check_values(desc, limits)?;
    check_features(desc, limits)?;
    if desc.unnormalized_coordinates {
        check_unnormalized(desc)?;
    }
    Ok(())
}

fn check_values(desc: &SamplerDesc, limits: &SamplerLimits) -> Result<(), SamplerError> {
    let anisotropy = desc.max_anisotropy.unwrap_or(1.0);
    let floats = [desc.mip_lod_bias, desc.min_lod, desc.max_lod, anisotropy];
    let filters = [desc.mag_filter, desc.min_filter];
    let cubic = filters.contains(&vk::Filter::CUBIC_EXT);
    let all_cubic = filters == [vk::Filter::CUBIC_EXT; 2];
    let rules = [
        (floats.iter().all(|value| !value.is_nan()), "a value is NaN"),
        (desc.min_lod <= desc.max_lod, "min_lod is above max_lod"),
        (
            desc.mip_lod_bias.abs() <= limits.max_lod_bias,
            "mip_lod_bias exceeds maxSamplerLodBias",
        ),
        (
            (1.0..=limits.max_anisotropy).contains(&anisotropy),
            "max_anisotropy is outside 1..=maxSamplerAnisotropy",
        ),
        (
            desc.max_anisotropy.is_none() || !cubic,
            "cubic filters can't be anisotropic",
        ),
        (
            !matches!(
                desc.border,
                BorderColor::Standard(
                    vk::BorderColor::FLOAT_CUSTOM_EXT | vk::BorderColor::INT_CUSTOM_EXT
                )
            ),
            "a custom border color needs CustomFloat or CustomInt",
        ),
        (
            desc.border.fits_its_format(),
            "a custom border color is integers when its format is, and floats otherwise",
        ),
        (
            desc.holds_known_values(),
            "a filter, mode or other value isn't one samplers have",
        ),
        (
            desc.compare.is_none() || !desc.takes_min_or_max(),
            "comparing samplers can't use min or max filtering",
        ),
        (
            all_cubic || !desc.clamps_to_range(),
            "clamping averages to the range of the texels needs cubic filters",
        ),
    ];
    first_broken(&rules).map_or(Ok(()), |rule| Err(SamplerError::Invalid(rule)))
}

fn check_features(desc: &SamplerDesc, limits: &SamplerLimits) -> Result<(), SamplerError> {
    let custom = !matches!(desc.border, BorderColor::Standard(_));
    let mirrored = desc
        .address_modes
        .contains(&vk::SamplerAddressMode::MIRROR_CLAMP_TO_EDGE);
    let rules = [
        (
            desc.max_anisotropy.is_none() || limits.anisotropy,
            "samplerAnisotropy",
        ),
        (
            !desc.takes_min_or_max() || limits.filter_minmax,
            "samplerFilterMinmax",
        ),
        (
            !mirrored || limits.mirror_clamp_to_edge,
            "samplerMirrorClampToEdge",
        ),
        (
            !desc.clamps_to_range() || limits.cubic_range_clamp,
            "cubicRangeClamp",
        ),
        (!custom || limits.custom_border_colors, "customBorderColors"),
        (
            desc.border.format() != Some(vk::Format::UNDEFINED)
                || limits.border_color_without_format,
            "customBorderColorWithoutFormat",
        ),
    ];
    first_broken(&rules).map_or(Ok(()), |feature| {
        Err(SamplerError::FeatureNotEnabled(feature))
    })
}

fn check_unnormalized(desc: &SamplerDesc) -> Result<(), SamplerError> {
    let clamped = |mode: vk::SamplerAddressMode| {
        mode == vk::SamplerAddressMode::CLAMP_TO_EDGE
            || mode == vk::SamplerAddressMode::CLAMP_TO_BORDER
    };
    let rules = [
        (
            desc.min_filter == desc.mag_filter,
            "min and mag filters differ",
        ),
        (
            desc.mipmap_mode == vk::SamplerMipmapMode::NEAREST,
            "mipmap mode isn't NEAREST",
        ),
        (
            desc.min_lod == 0.0 && desc.max_lod == 0.0,
            "lods aren't zero",
        ),
        (
            clamped(desc.address_modes[0]) && clamped(desc.address_modes[1]),
            "U or V doesn't clamp",
        ),
        (
            desc.max_anisotropy.is_none() && desc.compare.is_none(),
            "anisotropy or compare is set",
        ),
    ];
    first_broken(&rules).map_or(Ok(()), |_| {
        Err(SamplerError::Invalid(
            "unnormalized coordinates restrict filtering, lods and addressing",
        ))
    })
}

/// Checks the extra rules for a sampler with a YCbCr conversion whose chroma
/// filter is `chroma_filter`. Filters must equal the chroma filter, which is
/// stricter than the spec when a format allows separate reconstruction filters.
pub fn check_ycbcr(desc: &SamplerDesc, chroma_filter: vk::Filter) -> Result<(), SamplerError> {
    let clamped = desc
        .address_modes
        .iter()
        .all(|&mode| mode == vk::SamplerAddressMode::CLAMP_TO_EDGE);
    let rules = [
        (clamped, "YCbCr samplers must clamp to edge"),
        (
            desc.max_anisotropy.is_none(),
            "YCbCr samplers can't be anisotropic",
        ),
        (
            !desc.unnormalized_coordinates,
            "YCbCr samplers need normalized coordinates",
        ),
        (
            !desc.takes_min_or_max(),
            "YCbCr samplers can't use min or max filtering",
        ),
        (
            desc.min_filter == chroma_filter && desc.mag_filter == chroma_filter,
            "YCbCr sampler filters must match the chroma filter",
        ),
    ];
    first_broken(&rules).map_or(Ok(()), |rule| Err(SamplerError::Invalid(rule)))
}

fn first_broken(rules: &[(bool, &'static str)]) -> Option<&'static str> {
    rules
        .iter()
        .find(|(holds, _)| !holds)
        .map(|(_, rule)| *rule)
}

#[cfg(test)]
mod tests;
