//! Device groups: the physical devices that can act as one, the device
//! mask commands run on, dispatches from a base workgroup, and how a group
//! presents. Logical devices here are made from one physical device;
//! groups of several are deferred until a machine has one.

#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits a dispatch base")]
mod device_tests;
#[expect(unsafe_code, reason = "queries device groups and how they present")]
mod query;
mod rules;
#[cfg(test)]
mod rules_tests;

pub use self::query::{
    physical_device_groups, present_capabilities, present_rectangles, surface_present_modes,
    GroupPresentCapabilities, PhysicalDeviceGroup,
};
pub use self::rules::DeviceGroupError;
pub(crate) use self::rules::{check_device_mask, check_dispatch_base};

/// Physical devices in each logical device: one, until groups of several
/// are supported.
pub(crate) const GROUP_DEVICES: u32 = 1;
