//! Unit tests for device masks and dispatches from a base workgroup.

use super::rules::{check_device_mask, check_dispatch_base, DeviceGroupError};

#[test]
fn device_masks_name_devices_of_the_group() {
    assert_eq!(check_device_mask(0b1, 1), Ok(()));
    assert_eq!(check_device_mask(0b101, 3), Ok(()));
    for (mask, devices) in [(0, 1), (0b10, 1), (0b1000, 3)] {
        assert_eq!(
            check_device_mask(mask, devices),
            Err(DeviceGroupError::DeviceMask { mask, devices })
        );
    }
    assert_eq!(check_device_mask(u32::MAX, 32), Ok(()));
}

#[test]
fn a_dispatch_base_keeps_every_workgroup_within_the_limits() {
    let max = [65_535, 65_535, 65_535];
    assert_eq!(check_dispatch_base([0; 3], [1, 1, 1], max), Ok(()));
    assert_eq!(check_dispatch_base([4, 2, 0], [65_531, 1, 1], max), Ok(()));
    assert_eq!(check_dispatch_base([65_534, 0, 0], [0, 1, 1], max), Ok(()));
    assert_eq!(
        check_dispatch_base([0, 0, 65_535], [1, 1, 0], max),
        Err(DeviceGroupError::DispatchBase {
            base: 65_535,
            count: 0,
            max: 65_535,
        })
    );
    assert_eq!(
        check_dispatch_base([0, 65_535, 0], [1, 1, 1], max),
        Err(DeviceGroupError::DispatchBase {
            base: 65_535,
            count: 1,
            max: 65_535,
        })
    );
    assert_eq!(
        check_dispatch_base([0, 0, u32::MAX], [1, 1, 2], max),
        Err(DeviceGroupError::DispatchBase {
            base: u32::MAX,
            count: 2,
            max: 65_535,
        })
    );
}
