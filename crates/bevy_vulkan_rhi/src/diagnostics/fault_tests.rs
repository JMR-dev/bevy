//! Unit tests for reading device fault reports.

use ash::vk;

use super::fault::{is_device_lost, FaultAddress, VendorFault};
use crate::error::VulkanError;

fn address(reported: u64, precision: u64) -> vk::DeviceFaultAddressInfoEXT {
    vk::DeviceFaultAddressInfoEXT {
        address_type: vk::DeviceFaultAddressTypeEXT::READ_INVALID,
        reported_address: reported,
        address_precision: precision,
    }
}

#[test]
fn an_address_covers_its_precision() {
    let fault = FaultAddress::from_raw(&address(0x1234, 0x100));
    assert_eq!(fault.kind, vk::DeviceFaultAddressTypeEXT::READ_INVALID);
    assert_eq!(fault.range, 0x1200..0x1300);
}

#[test]
fn an_exact_address_covers_one_byte() {
    assert_eq!(
        FaultAddress::from_raw(&address(0x1234, 1)).range,
        0x1234..0x1235
    );
    assert_eq!(
        FaultAddress::from_raw(&address(0x1234, 0)).range,
        0x1234..0x1235
    );
}

#[test]
fn a_range_at_the_top_of_memory_stops_there() {
    let fault = FaultAddress::from_raw(&address(u64::MAX, 0x10));
    assert_eq!(fault.range, u64::MAX - 0xf..u64::MAX);
}

#[test]
fn reads_vendor_faults() {
    let mut raw = vk::DeviceFaultVendorInfoEXT {
        vendor_fault_code: 31,
        vendor_fault_data: 7,
        ..Default::default()
    };
    for (slot, byte) in raw.description.iter_mut().zip(b"MMU fault") {
        *slot = *byte as core::ffi::c_char;
    }
    let fault = VendorFault::from_raw(&raw);
    assert_eq!(
        (fault.description.as_str(), fault.code, fault.data),
        ("MMU fault", 31, 7)
    );
}

#[test]
fn only_device_lost_marks_a_loss() {
    let call = |result| VulkanError::Call {
        call: "vkQueueSubmit2",
        result,
    };
    assert!(is_device_lost(&call(vk::Result::ERROR_DEVICE_LOST)));
    assert!(!is_device_lost(&call(
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY
    )));
}
