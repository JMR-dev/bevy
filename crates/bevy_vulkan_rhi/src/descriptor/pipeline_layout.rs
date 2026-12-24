//! Pipeline layouts: set layouts plus push constant ranges.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::check_pipeline_backings;
use super::features::{layout_limits, stage_resource_limit};
use super::layout_limits::{check_limits, check_resources, Limit};
use super::push_constants::check_ranges;
use super::write_check::BufferLimits;
use super::{DescriptorError, SetLayout};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A pipeline layout. It retains its set layouts.
#[derive(Debug)]
pub struct PipelineLayout {
    raw: vk::PipelineLayout,
    set_layouts: Vec<Arc<SetLayout>>,
    push_constant_ranges: Vec<vk::PushConstantRange>,
    limits: BufferLimits,
    resources: Limit,
    device: Arc<DeviceShared>,
}

impl PipelineLayout {
    /// Makes a layout with `set_layouts` as sets 0, 1, … and push constant
    /// `ranges`.
    pub fn new(
        device: &Arc<DeviceShared>,
        name: &str,
        set_layouts: &[Arc<SetLayout>],
        ranges: &[vk::PushConstantRange],
    ) -> Result<Arc<Self>, VulkanError> {
        check(device, set_layouts, ranges)?;
        let raw_sets: Vec<_> = set_layouts.iter().map(|layout| layout.raw()).collect();
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&raw_sets)
            .push_constant_ranges(ranges);
        // SAFETY: the set layouts are alive, and they and the ranges were
        // checked against the device's limits.
        let raw = unsafe { device.raw().create_pipeline_layout(&info, None) }
            .during("vkCreatePipelineLayout")?;
        let layout = Self {
            raw,
            set_layouts: set_layouts.to_vec(),
            push_constant_ranges: ranges.to_vec(),
            limits: BufferLimits::new(device.limits()),
            resources: stage_resource_limit(device),
            device: device.clone(),
        };
        // SAFETY: the handle was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Arc::new(layout))
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::PipelineLayout {
        self.raw
    }

    /// The device the layout belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Refuses the layout for use on another device.
    pub(crate) fn require_on(&self, device: &DeviceShared) -> Result<(), DescriptorError> {
        let refusal = DescriptorError::Invalid("the pipeline layout is from another device");
        device.require_same(&self.device, refusal)
    }

    /// Refuses the layout for a pipeline with `stages` that draws to `colors`
    /// color attachments, if one of the stages could read more resources than
    /// the device allows.
    pub(crate) fn require_resources_for(
        &self,
        stages: vk::ShaderStageFlags,
        colors: u32,
    ) -> Result<(), DescriptorError> {
        let descs: Vec<_> = self
            .set_layouts
            .iter()
            .map(|layout| layout.desc())
            .collect();
        check_resources(&descs, &self.resources, stages, colors)
    }

    /// The set layouts, by set number.
    pub fn set_layouts(&self) -> &[Arc<SetLayout>] {
        &self.set_layouts
    }

    /// Whether the sets live in descriptor buffers, so pipelines using the
    /// layout are made for them.
    pub fn uses_descriptor_buffers(&self) -> bool {
        self.set_layouts
            .iter()
            .any(|layout| layout.desc().backing.uses_buffers())
    }

    /// The device limits buffer descriptors pushed through this layout meet.
    pub fn buffer_limits(&self) -> &BufferLimits {
        &self.limits
    }

    /// The push constant ranges.
    pub fn push_constant_ranges(&self) -> &[vk::PushConstantRange] {
        &self.push_constant_ranges
    }
}

impl Drop for PipelineLayout {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no pipeline or list uses it.
        unsafe { self.device.raw().destroy_pipeline_layout(self.raw, None) };
    }
}

fn check(
    device: &DeviceShared,
    set_layouts: &[Arc<SetLayout>],
    ranges: &[vk::PushConstantRange],
) -> Result<(), DescriptorError> {
    for layout in set_layouts {
        layout.require_on(device)?;
    }
    let limits = device.limits();
    check_ranges(ranges, limits.max_push_constants_size)?;
    let sets = u32::try_from(set_layouts.len()).unwrap_or(u32::MAX);
    if sets > limits.max_bound_descriptor_sets {
        return Err(DescriptorError::Limit {
            what: "maxBoundDescriptorSets",
            value: sets,
            max: limits.max_bound_descriptor_sets,
        });
    }
    let backings: Vec<_> = set_layouts.iter().map(|l| l.desc().backing).collect();
    check_pipeline_backings(&backings)?;
    let descs: Vec<_> = set_layouts.iter().map(|l| l.desc()).collect();
    check_limits(&descs, &layout_limits(device))
}
