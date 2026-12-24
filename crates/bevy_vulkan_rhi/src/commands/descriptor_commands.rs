//! Recording push constants and descriptor set binds.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::queue_rules::SHADERS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::descriptor::{
    check_dynamic_offsets, check_push, same_layout, DescriptorError, DescriptorSet, PipelineLayout,
    SetLayout,
};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::non_empty::non_empty;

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
        self.require_queue(SHADERS)?;
        layout.require_on(self.device_shared())?;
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
    ///
    /// The buffers the sets name when the list is submitted, not when they
    /// are bound, count as in use until the submission finishes.
    pub fn bind_descriptor_sets(
        &mut self,
        bind_point: vk::PipelineBindPoint,
        layout: &Arc<PipelineLayout>,
        first_set: u32,
        sets: &[&Arc<DescriptorSet>],
        dynamic_offsets: &[u32],
    ) -> Result<(), VulkanError> {
        self.require_bind_point(bind_point)?;
        let device = self.device_shared();
        let raw = check_bind(device, layout, first_set, sets, dynamic_offsets)?;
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
        self.retain_bound(layout, sets);
        Ok(())
    }

    /// Like [`Self::bind_descriptor_sets`], for the bind points of every
    /// pipeline stage in `stages` at once, through `VK_KHR_maintenance6`.
    pub fn bind_descriptor_sets_for_stages(
        &mut self,
        stages: vk::ShaderStageFlags,
        layout: &Arc<PipelineLayout>,
        first_set: u32,
        sets: &[&Arc<DescriptorSet>],
        dynamic_offsets: &[u32],
    ) -> Result<(), VulkanError> {
        self.require_stages(stages)?;
        let fns = self
            .device_shared()
            .maintenance6()
            .ok_or(CommandError::NeedsExtension("VK_KHR_maintenance6"))?;
        if stages.is_empty() {
            return Err(DescriptorError::Invalid("name at least one stage").into());
        }
        let device = self.device_shared();
        let raw = check_bind(device, layout, first_set, sets, dynamic_offsets)?;
        let mut info = vk::BindDescriptorSetsInfoKHR::default()
            .stage_flags(stages)
            .layout(layout.raw())
            .first_set(first_set)
            .descriptor_sets(&raw);
        if let Some(dynamic_offsets) = non_empty(dynamic_offsets) {
            info = info.dynamic_offsets(dynamic_offsets);
        }
        // SAFETY: as for `bind_descriptor_sets`, with the extension and its
        // feature enabled.
        unsafe { fns.cmd_bind_descriptor_sets2(self.raw(), &info) };
        self.retain_bound(layout, sets);
        Ok(())
    }

    fn retain_bound(&mut self, layout: &Arc<PipelineLayout>, sets: &[&Arc<DescriptorSet>]) {
        self.retain(layout.clone());
        self.sets.extend(sets.iter().copied().cloned());
    }
}

/// Checks `sets` and `dynamic_offsets` against `layout` from `first_set`,
/// and all of them against `device`, and returns the raw sets.
fn check_bind(
    device: &DeviceShared,
    layout: &PipelineLayout,
    first_set: u32,
    sets: &[&Arc<DescriptorSet>],
    dynamic_offsets: &[u32],
) -> Result<Vec<vk::DescriptorSet>, DescriptorError> {
    layout.require_on(device)?;
    for set in sets {
        let refusal = DescriptorError::Invalid("the descriptor set is from another device");
        device.require_same(set.layout().device(), refusal)?;
    }
    let expected = layouts_from(layout, first_set, sets.len())?;
    if sets
        .iter()
        .zip(expected)
        .any(|(set, expected)| !same_layout(set.layout(), expected))
    {
        return Err(DescriptorError::Invalid(
            "a set's layout doesn't match the pipeline layout",
        ));
    }
    let slots: Vec<_> = sets.iter().flat_map(|set| set.dynamic_slots()).collect();
    check_dynamic_offsets(&slots, dynamic_offsets, layout.buffer_limits())?;
    Ok(sets.iter().map(|set| set.raw()).collect())
}

/// The `count` set layouts of `layout` from `first_set`, which must be at
/// least one and within the layout.
pub(super) fn layouts_from(
    layout: &PipelineLayout,
    first_set: u32,
    count: usize,
) -> Result<&[Arc<SetLayout>], DescriptorError> {
    if count == 0 {
        return Err(DescriptorError::Invalid("bind at least one set"));
    }
    let first = first_set as usize;
    layout
        .set_layouts()
        .get(first..first.saturating_add(count))
        .ok_or(DescriptorError::Invalid(
            "the sets run past the pipeline layout's sets",
        ))
}
