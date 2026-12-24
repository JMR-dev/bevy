//! Checks for device-group recording: device masks and dispatches from a
//! base workgroup. No Vulkan calls.

/// Device-group work the RHI refuses before recording it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeviceGroupError {
    /// A device mask must name at least one device, and only devices the
    /// logical device was made from.
    #[error("device mask {mask:#x} doesn't fit a group of {devices} devices")]
    DeviceMask {
        /// The mask given.
        mask: u32,
        /// The devices in the logical device's group.
        devices: u32,
    },
    /// A dispatch's base workgroup must be below `maxComputeWorkGroupCount`,
    /// and the base plus the count within it.
    #[error("{count} workgroups from {base} don't fit maxComputeWorkGroupCount {max}")]
    DispatchBase {
        /// The first workgroup, in the dimension that overflows.
        base: u32,
        /// The workgroups dispatched in that dimension.
        count: u32,
        /// The limit in that dimension.
        max: u32,
    },
}

/// Checks `mask` names one or more of a group's `devices`.
pub(crate) fn check_device_mask(mask: u32, devices: u32) -> Result<(), DeviceGroupError> {
    // A shift of 32 or more leaves nothing outside the group.
    let outside = mask.checked_shr(devices).unwrap_or(0);
    if mask != 0 && outside == 0 {
        Ok(())
    } else {
        Err(DeviceGroupError::DeviceMask { mask, devices })
    }
}

/// Checks a dispatch of `count` workgroups from `base` stays within `max`.
/// The base must be below it even for no workgroups
/// (VUID-vkCmdDispatchBase-baseGroupX-00421 to -00423).
pub(crate) fn check_dispatch_base(
    base: [u32; 3],
    count: [u32; 3],
    max: [u32; 3],
) -> Result<(), DeviceGroupError> {
    for ((base, count), max) in base.into_iter().zip(count).zip(max) {
        let within = base < max && count <= max - base;
        if !within {
            return Err(DeviceGroupError::DispatchBase { base, count, max });
        }
    }
    Ok(())
}
