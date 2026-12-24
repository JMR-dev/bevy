//! Recording push descriptors, written straight into a command list.

use alloc::sync::Arc;

use ash::vk;

use super::recorder::CommandRecorder;
use super::CommandError;
use crate::descriptor::{
    check_write_devices, prepare_writes, push_set_layout, DescriptorError,
    DescriptorUpdateTemplate, DescriptorWrite, PipelineLayout, TemplateTarget,
};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Pushes `writes` into push descriptor set `set` of `layout` for later
    /// draws or dispatches at `bind_point`. The list retains what they name.
    ///
    /// # Safety
    /// Images must be in the written layouts when shaders read them.
    pub unsafe fn push_descriptor_set(
        &mut self,
        bind_point: vk::PipelineBindPoint,
        layout: &Arc<PipelineLayout>,
        set: u32,
        writes: &[DescriptorWrite<'_>],
    ) -> Result<(), VulkanError> {
        self.require_bind_point(bind_point)?;
        let fns = self.push_fns()?;
        if writes.is_empty() {
            return Err(DescriptorError::Invalid("push at least one descriptor write").into());
        }
        let device = self.device_shared();
        layout.require_on(device)?;
        check_write_devices(device, writes)?;
        let set_layout = push_set_layout(layout, set)?;
        let mut prepared = prepare_writes(set_layout.desc(), 0, writes, layout.buffer_limits())?;
        let mut chained = Vec::new();
        let raw = prepared.raw(vk::DescriptorSet::null(), &mut chained);
        // SAFETY: the writes were checked against the push set's layout; the
        // caller vouches for image layouts. What they name is retained below.
        unsafe { fns.cmd_push_descriptor_set(self.raw(), bind_point, layout.raw(), set, &raw) };
        drop(raw);
        self.retain(layout.clone());
        for held in prepared.held {
            if let Some(buffer) = &held.buffer {
                self.track_buffer(buffer);
            }
            self.retain(Arc::new(held));
        }
        Ok(())
    }

    /// Pushes the descriptors in `data`, laid out as `template`'s entries say.
    ///
    /// # Safety
    /// `data` must hold valid handles and layouts where the entries read
    /// them. The list doesn't retain or track what `data` names, so the
    /// caller:
    /// - keeps those resources alive until every submission using the list
    ///   finishes; and
    /// - doesn't access the buffers from the host while a submission using
    ///   the list is pending, since mapping them won't refuse.
    pub unsafe fn push_descriptor_set_with_template(
        &mut self,
        template: &Arc<DescriptorUpdateTemplate>,
        data: &[u8],
    ) -> Result<(), VulkanError> {
        let fns = self.push_fns()?;
        let TemplateTarget::Push {
            layout,
            bind_point,
            set,
        } = template.target()
        else {
            return Err(DescriptorError::Invalid("set templates update sets, not pushes").into());
        };
        layout.require_on(self.device_shared())?;
        self.require_bind_point(*bind_point)?;
        template.check_data(data)?;
        // SAFETY: `data` covers every byte the checked entries read; the
        // caller vouches for its handles. The template is retained below.
        unsafe {
            fns.cmd_push_descriptor_set_with_template(
                self.raw(),
                template.raw(),
                layout.raw(),
                *set,
                data.as_ptr().cast(),
            );
        }
        self.retain(template.clone());
        Ok(())
    }

    fn push_fns(&self) -> Result<&ash::khr::push_descriptor::Device, CommandError> {
        self.device_shared()
            .extension_fns
            .push_descriptor
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_KHR_push_descriptor"))
    }
}
