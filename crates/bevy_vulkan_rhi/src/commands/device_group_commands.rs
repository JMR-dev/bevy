//! Recording for device groups: which devices run later commands, and
//! dispatches that start from a base workgroup.

use super::queue_rules::{COMPUTE, TRANSFERS};
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::device_group::{check_device_mask, check_dispatch_base, GROUP_DEVICES};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Runs later commands on the devices `mask` names. A mask naming no
    /// device, or one outside the logical device's group, is refused.
    pub fn set_device_mask(&mut self, mask: u32) -> Result<(), VulkanError> {
        self.require_queue(TRANSFERS)?;
        check_device_mask(mask, GROUP_DEVICES)?;
        // SAFETY: the mask names devices of this group; it orders nothing.
        unsafe { self.device().cmd_set_device_mask(self.raw(), mask) };
        Ok(())
    }

    /// Dispatches `count` workgroups numbered from `base`, so the shader's
    /// workgroup IDs start there. Dispatches past the device's limits, or
    /// inside rendering, are refused before recording.
    ///
    /// # Safety
    ///
    /// As for [`Self::dispatch`], and a nonzero `base` needs the bound
    /// pipeline or shader made with the dispatch-base flag.
    pub unsafe fn dispatch_base(
        &mut self,
        base: [u32; 3],
        count: [u32; 3],
    ) -> Result<(), VulkanError> {
        self.require_queue(COMPUTE)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("dispatches").into());
        }
        let max = self.device_shared().limits().max_compute_work_group_count;
        check_dispatch_base(base, count, max)?;
        let ([x, y, z], [width, height, depth]) = (base, count);
        // SAFETY: the workgroups are within limits and outside rendering;
        // the caller vouches for the bound state and the flag.
        unsafe {
            self.device()
                .cmd_dispatch_base(self.raw(), x, y, z, width, height, depth);
        }
        Ok(())
    }
}
