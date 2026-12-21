//! Recording push constants and descriptor set binds.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::recorder::CommandRecorder;
use crate::descriptor::{
    check_dynamic_offsets, check_push, DescriptorError, DescriptorSet, PipelineLayout,
};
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

impl CommandRecorder<'_> {
    /// Binds `sets` as sets `first_set`, `first_set + 1`, … of `layout` for
    /// later draws or dispatches at `bind_point`, with one dynamic offset
    /// per dynamic descriptor. The list retains the sets and the layout.
    pub fn bind_descriptor_sets(
        &mut self,
        bind_point: vk::PipelineBindPoint,
        layout: &Arc<PipelineLayout>,
        first_set: u32,
        sets: &[&Arc<DescriptorSet>],
        dynamic_offsets: &[u32],
    ) -> Result<(), VulkanError> {
        check_sets(layout, first_set, sets)?;
        let slots: Vec<_> = sets.iter().flat_map(|set| set.dynamic_slots()).collect();
        if let Some(set) = sets.first() {
            check_dynamic_offsets(&slots, dynamic_offsets, set.limits())?;
        }
        let raw: Vec<_> = sets.iter().map(|set| set.raw()).collect();
        // SAFETY: the sets match the layout's set layouts, the offsets were
        // checked, and the sets and layout are retained below.
        unsafe {
            self.device().cmd_bind_descriptor_sets(
                self.raw(),
                bind_point,
                layout.raw(),
                first_set,
                &raw,
                dynamic_offsets,
            );
        }
        self.retain(layout.clone());
        for set in sets {
            for buffer in set.buffers() {
                self.track_buffer(&buffer);
            }
            self.retain((*set).clone());
        }
        Ok(())
    }
}

/// Checks that `sets` fit `layout` from `first_set`: each set's layout must
/// be the layout's, or one made from an equal description.
fn check_sets(
    layout: &PipelineLayout,
    first_set: u32,
    sets: &[&Arc<DescriptorSet>],
) -> Result<(), DescriptorError> {
    if sets.is_empty() {
        return Err(DescriptorError::Invalid("bind at least one set"));
    }
    let first = first_set as usize;
    let expected = layout
        .set_layouts()
        .get(first..first.saturating_add(sets.len()))
        .ok_or(DescriptorError::Invalid(
            "the sets run past the pipeline layout's sets",
        ))?;
    for (set, expected) in sets.iter().zip(expected) {
        let same = Arc::ptr_eq(set.layout(), expected)
            || set.layout().desc().key() == expected.desc().key();
        if !same {
            return Err(DescriptorError::Invalid(
                "a set's layout doesn't match the pipeline layout",
            ));
        }
    }
    Ok(())
}
