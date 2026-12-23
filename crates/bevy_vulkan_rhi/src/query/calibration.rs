//! Calibrated timestamps: device and host clocks sampled together, through
//! `VK_KHR_calibrated_timestamps` or, failing that, its EXT original.

use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use super::QueryError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::instance::InstanceShared;

/// Which extension serves calibrated timestamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationSource {
    /// `VK_KHR_calibrated_timestamps`.
    Khr,
    /// `VK_EXT_calibrated_timestamps`.
    Ext,
}

impl CalibrationSource {
    /// The KHR extension if `enabled` has it, otherwise the EXT one.
    pub fn pick(enabled: &[&CStr]) -> Option<Self> {
        let has = |name: &CStr| enabled.contains(&name);
        if has(ash::khr::calibrated_timestamps::NAME) {
            Some(Self::Khr)
        } else if has(ash::ext::calibrated_timestamps::NAME) {
            Some(Self::Ext)
        } else {
            None
        }
    }
}

/// The loaded function tables of whichever extension is enabled.
pub(crate) enum CalibrationFns {
    Khr(
        ash::khr::calibrated_timestamps::Instance,
        ash::khr::calibrated_timestamps::Device,
    ),
    Ext(
        ash::ext::calibrated_timestamps::Instance,
        ash::ext::calibrated_timestamps::Device,
    ),
}

impl CalibrationFns {
    /// Loads the tables for the extension in `enabled`, if any.
    pub(crate) fn load(
        instance: &InstanceShared,
        device: &ash::Device,
        enabled: &[&'static CStr],
    ) -> Option<Self> {
        let (entry, raw) = (&instance.entry, &instance.instance);
        Some(match CalibrationSource::pick(enabled)? {
            CalibrationSource::Khr => Self::Khr(
                ash::khr::calibrated_timestamps::Instance::new(entry, raw),
                ash::khr::calibrated_timestamps::Device::new(raw, device),
            ),
            CalibrationSource::Ext => Self::Ext(
                ash::ext::calibrated_timestamps::Instance::new(entry, raw),
                ash::ext::calibrated_timestamps::Device::new(raw, device),
            ),
        })
    }
}

impl core::fmt::Debug for CalibrationFns {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let source = match self {
            Self::Khr(..) => CalibrationSource::Khr,
            Self::Ext(..) => CalibrationSource::Ext,
        };
        f.debug_tuple("CalibrationFns").field(&source).finish()
    }
}

/// The time domains `device` can sample together.
pub fn time_domains(device: &DeviceShared) -> Result<Vec<vk::TimeDomainKHR>, VulkanError> {
    let physical = device.physical_device();
    let domains = match calibration(device)? {
        // SAFETY: the physical device belongs to the instance the tables came from.
        CalibrationFns::Khr(instance, _) => unsafe {
            instance.get_physical_device_calibrateable_time_domains(physical)
        },
        // SAFETY: as above.
        CalibrationFns::Ext(instance, _) => unsafe {
            instance.get_physical_device_calibrateable_time_domains(physical)
        },
    };
    domains.during("vkGetPhysicalDeviceCalibrateableTimeDomainsKHR")
}

/// Samples each of `domains`, all different, as close together as the
/// device can: one value per domain, and the largest gap between samples
/// in nanoseconds.
pub fn calibrated_timestamps(
    device: &DeviceShared,
    domains: &[vk::TimeDomainKHR],
) -> Result<(Vec<u64>, u64), VulkanError> {
    if domains.is_empty() {
        return Err(QueryError::Invalid("sample at least one time domain").into());
    }
    let offered = time_domains(device)?;
    if !domains.iter().all(|domain| offered.contains(domain)) {
        return Err(QueryError::Invalid("the device can't sample one of the time domains").into());
    }
    let repeats = |(index, domain)| domains[..index].contains(domain);
    if domains.iter().enumerate().any(repeats) {
        return Err(QueryError::Invalid("each time domain is sampled once per call").into());
    }
    let infos: Vec<_> = domains
        .iter()
        .map(|domain| vk::CalibratedTimestampInfoKHR::default().time_domain(*domain))
        .collect();
    let sampled = match calibration(device)? {
        // SAFETY: each domain is one the device offers, named once.
        CalibrationFns::Khr(_, functions) => unsafe { functions.get_calibrated_timestamps(&infos) },
        // SAFETY: as above.
        CalibrationFns::Ext(_, functions) => unsafe { functions.get_calibrated_timestamps(&infos) },
    };
    sampled.during("vkGetCalibratedTimestampsKHR")
}

fn calibration(device: &DeviceShared) -> Result<&CalibrationFns, QueryError> {
    device
        .extension_fns
        .calibration
        .as_ref()
        .ok_or(QueryError::NeedsExtension("VK_KHR_calibrated_timestamps"))
}

#[cfg(test)]
mod tests {
    use super::CalibrationSource;

    #[test]
    fn prefers_the_khr_extension() {
        let khr = ash::khr::calibrated_timestamps::NAME;
        let ext = ash::ext::calibrated_timestamps::NAME;
        assert_eq!(
            CalibrationSource::pick(&[ext, khr]),
            Some(CalibrationSource::Khr)
        );
        assert_eq!(
            CalibrationSource::pick(&[ext]),
            Some(CalibrationSource::Ext)
        );
        assert_eq!(CalibrationSource::pick(&[]), None);
    }
}
