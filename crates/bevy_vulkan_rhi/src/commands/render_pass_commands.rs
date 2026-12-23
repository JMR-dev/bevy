//! Recording render passes: beginning one on a framebuffer, stepping
//! through its subpasses, and ending it on the last. Draws inside count as
//! rendering, as with dynamic rendering. Subpass contents are recorded
//! inline; secondary lists inside render passes are deferred.

use alloc::sync::Arc;

use ash::vk;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::secondary::ListKind;
use super::CommandError;
use crate::error::VulkanError;
use crate::render_pass::{check_render_area, Framebuffer, RenderPassError, SubpassProgress};

const NO_RENDER_PASS: RenderPassError = RenderPassError::Invalid("no render pass is in progress");

impl CommandRecorder<'_> {
    /// Begins `framebuffer`'s render pass over `area`, part or all of the
    /// framebuffer, in its first subpass, in a primary list. `clears`
    /// holds a value for each attachment up to the last one cleared.
    ///
    /// # Safety
    ///
    /// The framebuffer's images must be in the layouts the pass's
    /// attachments start in, and barriers or the pass's external
    /// dependencies must order their earlier accesses.
    pub unsafe fn begin_render_pass(
        &mut self,
        framebuffer: &Arc<Framebuffer>,
        area: vk::Rect2D,
        clears: &[vk::ClearValue],
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        if self.kind != ListKind::Primary {
            return Err(CommandError::WrongLevel.into());
        }
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("render passes").into());
        }
        let render_pass = framebuffer.render_pass();
        let refusal = "the framebuffer is from another device";
        self.require_own(render_pass.device(), refusal)?;
        check_render_area(area, framebuffer.extent())?;
        if clears.len() < render_pass.clear_count() as usize {
            return Err(RenderPassError::Invalid(
                "a clear value is missing for a cleared attachment",
            )
            .into());
        }
        let info = vk::RenderPassBeginInfo::default()
            .render_pass(render_pass.raw())
            .framebuffer(framebuffer.raw())
            .render_area(area)
            .clear_values(clears);
        let begin = vk::SubpassBeginInfo::default().contents(vk::SubpassContents::INLINE);
        // SAFETY: outside rendering, with enough clear values and an area
        // inside the framebuffer; the caller vouches for the layouts and
        // ordering.
        unsafe {
            self.device()
                .cmd_begin_render_pass2(self.raw(), &info, &begin);
        }
        self.rendering = Some(vk::RenderingFlags::empty());
        self.subpass = Some(SubpassProgress::new(
            render_pass.subpass_count(),
            render_pass.is_multiview(),
        ));
        self.rendering_count = self.rendering_count.wrapping_add(1);
        self.retain(framebuffer.clone());
        Ok(())
    }

    /// Moves to the render pass's next subpass. Queries begun in a subpass
    /// must end in it, and transform feedback must have ended.
    ///
    /// # Safety
    ///
    /// The pass's dependencies must order the subpasses' accesses.
    pub unsafe fn next_subpass(&mut self) -> Result<(), VulkanError> {
        self.feedback.check_finished()?;
        self.subpass.as_mut().ok_or(NO_RENDER_PASS)?.advance()?;
        let begin = vk::SubpassBeginInfo::default().contents(vk::SubpassContents::INLINE);
        let end = vk::SubpassEndInfo::default();
        // SAFETY: a render pass is in progress with a subpass to come.
        unsafe { self.device().cmd_next_subpass2(self.raw(), &begin, &end) };
        self.rendering_count = self.rendering_count.wrapping_add(1);
        Ok(())
    }

    /// Ends the render pass, from its last subpass.
    ///
    /// # Safety
    ///
    /// Transform feedback, conditional rendering and queries begun inside
    /// the pass must have ended.
    pub unsafe fn end_render_pass(&mut self) -> Result<(), VulkanError> {
        self.subpass.as_ref().ok_or(NO_RENDER_PASS)?.check_last()?;
        // SAFETY: a render pass is in progress, in its last subpass.
        unsafe {
            self.device()
                .cmd_end_render_pass2(self.raw(), &vk::SubpassEndInfo::default());
        }
        self.rendering = None;
        self.subpass = None;
        Ok(())
    }
}
