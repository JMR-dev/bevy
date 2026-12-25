//! Conditional rendering (`VK_EXT_conditional_rendering`): commands that
//! run only when a value in a buffer is nonzero, or zero when inverted.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::check_args;
use super::queue_rules::SHADERS;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Makes the draws, dispatches and clears that follow run only when
    /// the `u32` at `offset` in `buffer` is nonzero, or zero when
    /// `inverted`, until [`Self::end_conditional_rendering`] in the same
    /// rendering scope. Needs `conditionalRendering`; it doesn't nest.
    ///
    /// # Safety
    ///
    /// The value is written, and ordered before this as
    /// [`crate::barrier::Access::ConditionalRenderingRead`].
    pub unsafe fn begin_conditional_rendering(
        &mut self,
        buffer: &Arc<Buffer>,
        offset: u64,
        inverted: bool,
    ) -> Result<(), VulkanError> {
        self.require_queue(SHADERS)?;
        self.require_feature(Feature::CONDITIONAL_RENDERING)?;
        let begin = self.conditional_fns()?.cmd_begin_conditional_rendering_ext;
        self.require_usage(
            buffer,
            vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT,
            "CONDITIONAL_RENDERING_EXT",
        )?;
        check_args(offset, 4, buffer.size())?;
        let scope = self.rendering_scope();
        self.conditional.begin(scope)?;
        let flags = if inverted {
            vk::ConditionalRenderingFlagsEXT::INVERTED
        } else {
            vk::ConditionalRenderingFlagsEXT::empty()
        };
        let info = vk::ConditionalRenderingBeginInfoEXT::default()
            .buffer(buffer.raw())
            .offset(offset)
            .flags(flags);
        // SAFETY: the feature is on, the value's place was checked, and
        // conditional rendering wasn't active; the caller vouches for the
        // value's ordering.
        unsafe { begin(self.raw(), &info) };
        self.track_buffer(buffer);
        Ok(())
    }

    /// Ends conditional rendering, in the rendering scope it began in.
    pub fn end_conditional_rendering(&mut self) -> Result<(), VulkanError> {
        let end = self.conditional_fns()?.cmd_end_conditional_rendering_ext;
        let scope = self.rendering_scope();
        self.conditional.end(scope)?;
        // SAFETY: conditional rendering is active and began in this scope.
        unsafe { end(self.raw()) };
        Ok(())
    }

    fn conditional_fns(&self) -> Result<&ash::ext::conditional_rendering::DeviceFn, CommandError> {
        self.device_shared()
            .extension_fns
            .conditional_rendering
            .as_ref()
            .map(ash::ext::conditional_rendering::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_EXT_conditional_rendering"))
    }
}
