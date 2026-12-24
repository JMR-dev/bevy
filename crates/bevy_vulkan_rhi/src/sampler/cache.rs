//! Samplers, shared through a cache keyed on their description.

use alloc::sync::Arc;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::cubic_rules::check_cubic;
use super::desc::{
    check, check_ycbcr, BorderColor, SamplerDesc, SamplerError, SamplerKey, SamplerLimits,
};
use super::limits::{cubic_filtering, query, SamplerCounts};
use super::ycbcr::YcbcrConversion;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A sampler. It retains its YCbCr conversion, if it has one.
#[derive(Debug)]
pub struct Sampler {
    raw: vk::Sampler,
    custom_border: bool,
    ycbcr: Option<Arc<YcbcrConversion>>,
    device: Arc<DeviceShared>,
}

impl Sampler {
    /// The `VkSampler`.
    pub fn raw(&self) -> vk::Sampler {
        self.raw
    }

    /// The device it was made on.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Whether its border color is a custom one.
    pub(crate) fn has_custom_border(&self) -> bool {
        self.custom_border
    }

    /// The YCbCr conversion it samples through, if any.
    pub fn ycbcr(&self) -> Option<&Arc<YcbcrConversion>> {
        self.ycbcr.as_ref()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list or descriptor uses it.
        unsafe { self.device.raw().destroy_sampler(self.raw, None) };
        self.device.samplers.remove(self.custom_border);
    }
}

/// The samplers one cache holds, by what they were made from.
type Entries = HashMap<SamplerKey, Arc<Sampler>>;

/// Shares one sampler per description. The device limits how many samplers
/// exist at once, so when it or the cache is full, the cache drops the
/// samplers only it holds, then fails with [`SamplerError::LimitReached`] if
/// that made no room. Every cache's samplers count toward the device's
/// limit until they are destroyed; samplers made without a cache don't.
#[derive(Debug)]
pub struct SamplerCache {
    entries: Mutex<Entries>,
    limits: SamplerLimits,
    /// How many samplers the device allows.
    counts: SamplerCounts,
    /// How many samplers this cache holds at most.
    capacity: u32,
    device: Arc<DeviceShared>,
}

impl SamplerCache {
    /// A cache holding up to the device's `maxSamplerAllocationCount`.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self::with_capacity(device, u32::MAX)
    }

    /// A cache holding at most `capacity` samplers, or the device's limit if
    /// that is lower.
    pub fn with_capacity(device: &Arc<DeviceShared>, capacity: u32) -> Self {
        let (limits, counts) = query(device);
        Self {
            entries: Mutex::new(HashMap::new()),
            limits,
            counts,
            capacity: capacity.min(counts.samplers),
            device: device.clone(),
        }
    }

    /// The sampler for `desc`, made if the cache doesn't hold one.
    pub fn get(&self, desc: &SamplerDesc) -> Result<Arc<Sampler>, VulkanError> {
        self.get_or_create(desc, None)
    }

    /// The sampler for `desc` sampling through `conversion`.
    pub fn get_ycbcr(
        &self,
        desc: &SamplerDesc,
        conversion: &Arc<YcbcrConversion>,
    ) -> Result<Arc<Sampler>, VulkanError> {
        let refusal = SamplerError::Invalid("the conversion is from another device");
        self.device.require_same(conversion.device(), refusal)?;
        check_ycbcr(desc, conversion.chroma_filter())?;
        self.get_or_create(desc, Some(conversion))
    }

    /// How many samplers the cache holds.
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Whether the cache holds no samplers.
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    fn get_or_create(
        &self,
        desc: &SamplerDesc,
        ycbcr: Option<&Arc<YcbcrConversion>>,
    ) -> Result<Arc<Sampler>, VulkanError> {
        check(desc, &self.limits)?;
        let filters = [desc.mag_filter, desc.min_filter];
        let cubic = cubic_filtering(&self.device);
        check_cubic(&filters, desc.takes_min_or_max(), cubic)?;
        let handle = ycbcr.map_or(vk::SamplerYcbcrConversion::null(), |c| c.raw());
        let key = SamplerKey::with_ycbcr(desc, handle);
        let mut entries = self.entries();
        if let Some(sampler) = entries.get(&key) {
            return Ok(sampler.clone());
        }
        let custom = desc.border.format().is_some();
        self.count_new(&mut entries, custom)?;
        let made = create(&self.device, desc, ycbcr);
        let sampler = Arc::new(made.inspect_err(|_| self.device.samplers.remove(custom))?);
        entries.insert(key, sampler.clone());
        Ok(sampler)
    }

    /// Counts a sampler about to be made, dropping the samplers only the
    /// cache holds if there is no room for it otherwise.
    fn count_new(&self, entries: &mut Entries, custom: bool) -> Result<(), SamplerError> {
        let count = |entries: &Entries| {
            if entries.len() >= self.capacity as usize {
                return Err(SamplerError::LimitReached(self.capacity));
            }
            self.device.samplers.add(self.counts, custom)
        };
        count(entries).or_else(|_| {
            entries.retain(|_, sampler| Arc::strong_count(sampler) > 1);
            count(entries)
        })
    }

    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Makes a sampler the caller has counted, whose drop uncounts it.
fn create(
    device: &Arc<DeviceShared>,
    desc: &SamplerDesc,
    ycbcr: Option<&Arc<YcbcrConversion>>,
) -> Result<Sampler, VulkanError> {
    let [u, v, w] = desc.address_modes;
    let mut info = vk::SamplerCreateInfo::default()
        .mag_filter(desc.mag_filter)
        .min_filter(desc.min_filter)
        .mipmap_mode(desc.mipmap_mode)
        .address_mode_u(u)
        .address_mode_v(v)
        .address_mode_w(w)
        .mip_lod_bias(desc.mip_lod_bias)
        .anisotropy_enable(desc.max_anisotropy.is_some())
        .max_anisotropy(desc.max_anisotropy.unwrap_or(1.0))
        .compare_enable(desc.compare.is_some())
        .compare_op(desc.compare.unwrap_or(vk::CompareOp::NEVER))
        .min_lod(desc.min_lod)
        .max_lod(desc.max_lod)
        .unnormalized_coordinates(desc.unnormalized_coordinates);
    let mut reduction = vk::SamplerReductionModeCreateInfo::default();
    if let Some(mode) = desc.reduction {
        reduction = reduction.reduction_mode(mode);
        info = info.push_next(&mut reduction);
    }
    let mut custom = vk::SamplerCustomBorderColorCreateInfoEXT::default();
    info = match desc.border {
        BorderColor::Standard(color) => info.border_color(color),
        BorderColor::CustomFloat { color, format } => {
            custom = custom
                .custom_border_color(vk::ClearColorValue { float32: color })
                .format(format);
            info.border_color(vk::BorderColor::FLOAT_CUSTOM_EXT)
                .push_next(&mut custom)
        }
        BorderColor::CustomInt { color, format } => {
            custom = custom
                .custom_border_color(vk::ClearColorValue { int32: color })
                .format(format);
            info.border_color(vk::BorderColor::INT_CUSTOM_EXT)
                .push_next(&mut custom)
        }
    };
    let mut conversion = vk::SamplerYcbcrConversionInfo::default();
    if let Some(ycbcr) = ycbcr {
        conversion = conversion.conversion(ycbcr.raw());
        info = info.push_next(&mut conversion);
    }
    // SAFETY: the description passed `check` against this device's limits
    // and features, and every chained struct outlives the call.
    let raw = unsafe { device.raw().create_sampler(&info, None) }.during("vkCreateSampler")?;
    Ok(Sampler {
        raw,
        custom_border: desc.border.format().is_some(),
        ycbcr: ycbcr.cloned(),
        device: device.clone(),
    })
}
