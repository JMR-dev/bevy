//! Recording push constants and descriptor set binds.

use alloc::sync::Arc;

use ash::vk;

use super::recorder::CommandRecorder;
use crate::descriptor::{check_push, DescriptorError, PipelineLayout};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Sets `bytes` of push constants at `offset` for `stages` of pipelines
    /// using `layout`. Later draws and dispatches read them.
    pub fn push_constants(
        &mut self,
        layout: &Arc<PipelineLayout>,
        stages: vk::ShaderStageFlags,
        offset: u32,
        bytes: &[u8],
    ) -> Result<(), VulkanError> {
        let size = u32::try_from(bytes.len())
            .map_err(|_| DescriptorError::Invalid("push constants are too large"))?;
        check_push(layout.push_constant_ranges(), stages, offset, size)?;
        // SAFETY: the push fits the layout's ranges for these stages, and the
        // layout is retained below.
        unsafe {
            self.device()
                .cmd_push_constants(self.raw(), layout.raw(), stages, offset, bytes);
        }
        self.retain(layout.clone());
        Ok(())
    }
}
