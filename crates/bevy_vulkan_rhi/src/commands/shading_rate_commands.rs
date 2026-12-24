//! Setting the fragment shading rate while recording. ash offers the
//! command only raw.

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::shading_rate::{
    check_fragment_shading_rate, check_rates_enabled, shading_rate_support, FragmentShadingRate,
};

impl CommandRecorder<'_> {
    /// Sets the fragment shading rate for pipelines that leave it
    /// dynamic. Needs one of the pipeline, primitive and attachment shading
    /// rate features. Rates the device can't use are refused before
    /// recording.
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
        let support = shading_rate_support(device);
        check_rates_enabled(&support)?;
        check_fragment_shading_rate(&rate, &support)?;
        let set = fns.fp().cmd_set_fragment_shading_rate_khr;
        // SAFETY: the extension is enabled and the rate checked against
        // the device; the pointers outlive the call.
        unsafe { set(self.raw(), &rate.fragment_size, &rate.combiner_ops) };
        self.dynamic
            .set(vk::DynamicState::FRAGMENT_SHADING_RATE_KHR);
        Ok(())
    }
}
