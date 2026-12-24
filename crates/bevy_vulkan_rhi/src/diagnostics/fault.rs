//! What a lost device reports: `VK_EXT_device_fault`'s description and
//! faulting addresses, and the checkpoints each queue reached.

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use ash::vk;

use super::tools::text;
use super::DiagnosticsError;
use crate::commands::QueueTimeline;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// An address the device faulted on, widened to the precision it reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultAddress {
    /// What kind of access faulted.
    pub kind: vk::DeviceFaultAddressTypeEXT,
    /// The bytes the fault lies in.
    pub range: Range<u64>,
}

impl FaultAddress {
    /// Reads `raw`. Its precision is a power of two; zero is read as one.
    pub fn from_raw(raw: &vk::DeviceFaultAddressInfoEXT) -> Self {
        let precision = raw
            .address_precision
            .max(1)
            .checked_next_power_of_two()
            .unwrap_or(1 << 63);
        let start = raw.reported_address & !(precision - 1);
        Self {
            kind: raw.address_type,
            range: start..start.saturating_add(precision),
        }
    }
}

/// A fault in the vendor's own terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorFault {
    /// What happened.
    pub description: String,
    /// The vendor's fault code.
    pub code: u64,
    /// The vendor's data for it.
    pub data: u64,
}

impl VendorFault {
    /// Reads `raw`.
    pub fn from_raw(raw: &vk::DeviceFaultVendorInfoEXT) -> Self {
        Self {
            description: text(&raw.description),
            code: raw.vendor_fault_code,
            data: raw.vendor_fault_data,
        }
    }
}

/// What `VK_EXT_device_fault` says about a loss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultReport {
    /// A description of the fault.
    pub description: String,
    /// The addresses involved.
    pub addresses: Vec<FaultAddress>,
    /// Vendor-specific faults.
    pub vendor: Vec<VendorFault>,
}

/// A checkpoint a queue reached before the loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The stage that reached it.
    pub stage: vk::PipelineStageFlags,
    /// The marker recorded with it.
    pub marker: usize,
}

/// Whether `error` reports a lost device.
pub fn is_device_lost(error: &VulkanError) -> bool {
    matches!(
        error,
        VulkanError::Call {
            result: vk::Result::ERROR_DEVICE_LOST,
            ..
        }
    )
}

/// The fault report of `device`, which one of this crate's calls must have
/// found lost. Needs `VK_EXT_device_fault` with its `deviceFault` feature.
pub fn fault_report(device: &DeviceShared) -> Result<FaultReport, VulkanError> {
    let functions = device
        .extension_fns
        .device_fault
        .as_ref()
        .ok_or(DiagnosticsError::NeedsExtension("VK_EXT_device_fault"))?;
    if !device.is_loss_confirmed() {
        return Err(DiagnosticsError::Invalid("the device isn't lost").into());
    }
    let get = functions.fp().get_device_fault_info_ext;
    let handle = device.raw().handle();
    let mut counts = vk::DeviceFaultCountsEXT::default();
    // SAFETY: the extension is on and the device is lost; a null info asks
    // for the counts only.
    unsafe { get(handle, &raw mut counts, core::ptr::null_mut()) }
        .result()
        .during("vkGetDeviceFaultInfoEXT")?;
    let mut addresses =
        alloc::vec![vk::DeviceFaultAddressInfoEXT::default(); counts.address_info_count as usize];
    let mut vendor =
        alloc::vec![vk::DeviceFaultVendorInfoEXT::default(); counts.vendor_info_count as usize];
    // Vendor binary dumps are left out; neither driver here offers them.
    counts.vendor_binary_size = 0;
    let mut info = vk::DeviceFaultInfoEXT {
        p_address_infos: addresses.as_mut_ptr(),
        p_vendor_infos: vendor.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: the arrays hold the counts passed, and no binary is asked for.
    let result = unsafe { get(handle, &raw mut counts, &raw mut info) };
    if result != vk::Result::INCOMPLETE {
        result.result().during("vkGetDeviceFaultInfoEXT")?;
    }
    addresses.truncate(counts.address_info_count as usize);
    vendor.truncate(counts.vendor_info_count as usize);
    Ok(FaultReport {
        description: text(&info.description),
        addresses: addresses.iter().map(FaultAddress::from_raw).collect(),
        vendor: vendor.iter().map(VendorFault::from_raw).collect(),
    })
}

/// The last checkpoints `timeline`'s queue reached, once one of this crate's
/// calls has found its device lost. Needs
/// `VK_NV_device_diagnostic_checkpoints`.
pub fn queue_checkpoints(timeline: &QueueTimeline) -> Result<Vec<Checkpoint>, VulkanError> {
    let device = timeline.device();
    let functions =
        device
            .extension_fns
            .checkpoints
            .as_ref()
            .ok_or(DiagnosticsError::NeedsExtension(
                "VK_NV_device_diagnostic_checkpoints",
            ))?;
    if !device.is_loss_confirmed() {
        return Err(DiagnosticsError::Invalid("the device isn't lost").into());
    }
    let queue = timeline.queue().lock();
    // SAFETY: the extension is on, the device is lost and the queue is
    // locked.
    let count = unsafe { functions.get_queue_checkpoint_data_len(*queue) };
    let mut raw = alloc::vec![vk::CheckpointDataNV::default(); count];
    // SAFETY: as above; `raw` holds `count` entries.
    unsafe { functions.get_queue_checkpoint_data(*queue, &mut raw) };
    Ok(raw
        .iter()
        .map(|point| Checkpoint {
            stage: point.stage,
            marker: point.p_checkpoint_marker.addr(),
        })
        .collect())
}
