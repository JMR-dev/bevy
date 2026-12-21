//! Conditional rendering (`VK_EXT_conditional_rendering`): commands that
//! run only when a value in a buffer is nonzero, or zero when inverted.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::check_args;
use super::recorder::require_usage;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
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
        self.require_feature("conditionalRendering")?;
        let begin = self.conditional_fns()?.cmd_begin_conditional_rendering_ext;
        require_usage(
            buffer,
            vk::BufferUsageFlags::CONDITIONAL_RENDERING_EXT,
            "CONDITIONAL_RENDERING_EXT",
        )?;
        check_args(offset, 4, buffer.size())?;
        let scope = self.rendering.map(|_| self.rendering_count);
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
        let scope = self.rendering.map(|_| self.rendering_count);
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

/// Whether conditional rendering is active in a list, and where it began.
#[derive(Debug, Default)]
pub(crate) struct ConditionalScope {
    /// The rendering scope it began in, while active: the rendering
    /// instance, or `None` outside rendering.
    active: Option<Option<u32>>,
}

impl ConditionalScope {
    /// Conditional rendering begins in `rendering`; it doesn't nest.
    pub(crate) fn begin(&mut self, rendering: Option<u32>) -> Result<(), CommandError> {
        if self.active.is_some() {
            return Err(CommandError::Invalid(
                "conditional rendering is already active",
            ));
        }
        self.active = Some(rendering);
        Ok(())
    }

    /// Conditional rendering ends in `rendering`, the scope it began in.
    pub(crate) fn end(&mut self, rendering: Option<u32>) -> Result<(), CommandError> {
        match self.active {
            None => Err(CommandError::Invalid("conditional rendering isn't active")),
            Some(began) if began != rendering => Err(CommandError::Invalid(
                "conditional rendering ends in the rendering scope it began in",
            )),
            Some(_) => {
                self.active = None;
                Ok(())
            }
        }
    }

    /// Checks a list may end: conditional rendering isn't active.
    pub(crate) fn check_finished(&self) -> Result<(), CommandError> {
        match self.active {
            Some(_) => Err(CommandError::Invalid(
                "conditional rendering is still active",
            )),
            None => Ok(()),
        }
    }
}
