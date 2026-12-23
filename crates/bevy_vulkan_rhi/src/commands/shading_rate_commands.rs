//! Setting the fragment shading rate while recording. ash offers the
//! command only raw.

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::shading_rate::{check_fragment_shading_rate, shading_rate_support, FragmentShadingRate};

impl CommandRecorder<'_> {
    /// Sets the fragment shading rate for pipelines that leave it
    /// dynamic. Rates the device can't use are refused before recording.
    pub fn set_fragment_shading_rate(
        &mut self,
        rate: FragmentShadingRate,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let device = self.device_shared();
        let fns = device
            .extension_fns
            .fragment_shading_rate
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_KHR_fragment_shading_rate"))?;
        check_fragment_shading_rate(&rate, &shading_rate_support(device))?;
        let set = fns.fp().cmd_set_fragment_shading_rate_khr;
        // SAFETY: the extension is enabled and the rate checked against
        // the device; the pointers outlive the call.
        unsafe { set(self.raw(), &rate.fragment_size, &rate.combiner_ops) };
        self.dynamic
            .set(vk::DynamicState::FRAGMENT_SHADING_RATE_KHR);
        Ok(())
    }
}
