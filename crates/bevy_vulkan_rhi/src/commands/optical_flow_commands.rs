//! Running optical flow sessions.

use alloc::sync::Arc;

use ash::vk;

use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::non_empty::non_empty;
use crate::optical_flow::rules::check_execute;
use crate::optical_flow::session::optical_flow_fns;
use crate::optical_flow::OpticalFlowSession;

impl CommandRecorder<'_> {
    /// Runs `session` over the images bound to it, within `regions` when
    /// the session allows regions of interest. Records outside rendering,
    /// on a queue family that supports optical flow. Order the inputs'
    /// writes before it as [`crate::barrier::Access::OpticalFlowRead`],
    /// and the outputs' later use after
    /// [`crate::barrier::Access::OpticalFlowWrite`].
    ///
    /// # Safety
    ///
    /// The session's bound images hold its inputs, in the general layout,
    /// and nothing else uses its outputs while it runs.
    ///
    /// Every point the session uses has an image bound: always the input,
    /// the reference and the flow vectors, and with their session flags
    /// the hints, the costs, the global flow and, for both directions, the
    /// backward flow vectors and costs.
    pub unsafe fn optical_flow_execute(
        &mut self,
        session: &Arc<OpticalFlowSession>,
        regions: &[vk::Rect2D],
    ) -> Result<(), VulkanError> {
        let fns = optical_flow_fns(self.device_shared())?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("optical flow executions").into());
        }
        let family = self.device_shared().queue_family_flags(self.family());
        if !family.contains(vk::QueueFlags::OPTICAL_FLOW_NV) {
            return Err(CommandError::Invalid(
                "optical flow records on a queue family that supports it",
            )
            .into());
        }
        check_execute(regions, session.flags(), session.max_regions())?;
        let mut info = vk::OpticalFlowExecuteInfoNV::default();
        if let Some(regions) = non_empty(regions) {
            info = info.regions(regions);
        }
        // SAFETY: the extension is on, the queue and regions are checked,
        // and the caller vouches for the bound images.
        unsafe { (fns.cmd_optical_flow_execute_nv)(self.raw(), session.raw(), &info) };
        self.retain(session.clone());
        for view in session.bound_views() {
            self.retain(view);
        }
        Ok(())
    }
}
