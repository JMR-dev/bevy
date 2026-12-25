//! Compute pipelines NVIDIA's generated commands can bind
//! (`VK_NV_device_generated_commands_compute`): each saves metadata into a
//! buffer, and sequences name it by that metadata's address.

use alloc::sync::Arc;

use ash::vk;

use super::compute::{create_compute, with_compute_info, Metadata};
use super::{ComputePipelineDesc, Pipeline};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::commands::CommandError;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// The extension's functions, if it and `deviceGeneratedComputePipelines`
/// are on.
pub(crate) fn compute_fns(
    device: &DeviceShared,
) -> Result<&ash::nv::device_generated_commands_compute::Device, CommandError> {
    let fns = device
        .extension_fns
        .device_generated_commands_compute
        .as_ref()
        .ok_or(CommandError::NeedsExtension(
            "VK_NV_device_generated_commands_compute",
        ))?;
    let feature = Feature::DEVICE_GENERATED_COMPUTE_PIPELINES;
    if !device.has(feature) {
        return Err(CommandError::FeatureNotEnabled(feature.name()));
    }
    Ok(fns)
}

impl Pipeline {
    /// The metadata memory an indirectly bindable pipeline from `desc`
    /// needs.
    ///
    /// # Safety
    ///
    /// As for [`Self::compute`].
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{ComputePipelineDesc, Pipeline};
    /// # fn make(desc: &ComputePipelineDesc<'_>) {
    /// Pipeline::compute_indirect_requirements(desc);
    /// # }
    /// ```
    pub unsafe fn compute_indirect_requirements(
        desc: &ComputePipelineDesc<'_>,
    ) -> Result<vk::MemoryRequirements, VulkanError> {
        let fns = compute_fns(desc.layout.device())?;
        let bindable = vk::PipelineCreateFlags2KHR::INDIRECT_BINDABLE_NV;
        with_compute_info(desc, bindable, None, |info, _| {
            let mut requirements = vk::MemoryRequirements2::default();
            // SAFETY: the extension is on, the info is complete, and the
            // caller vouches for the stage.
            unsafe { fns.get_pipeline_indirect_memory_requirements(info, &mut requirements) };
            Ok(requirements.memory_requirements)
        })
    }

    /// A compute pipeline generated commands can bind, saving its metadata
    /// at `offset` in `buffer`, which needs `TRANSFER_DST` and
    /// `INDIRECT_BUFFER` usage and an address. Record
    /// [`crate::commands::CommandRecorder::update_pipeline_indirect_buffer`]
    /// before generated commands use it.
    ///
    /// # Safety
    ///
    /// As for [`Self::compute`].
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{ComputePipelineDesc, Pipeline};
    /// # fn make(desc: &ComputePipelineDesc<'_>, buffer: &std::sync::Arc<bevy_vulkan_rhi::buffer::Buffer>) {
    /// Pipeline::compute_indirect(desc, (buffer, 0));
    /// # }
    /// ```
    pub unsafe fn compute_indirect(
        desc: &ComputePipelineDesc<'_>,
        (buffer, offset): (&Arc<Buffer>, u64),
    ) -> Result<Arc<Self>, VulkanError> {
        let device = desc.layout.device();
        compute_fns(device)?;
        let refusal = CommandError::Invalid("the metadata buffer is from another device");
        device.require_same(buffer.device(), refusal)?;
        let usage = vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::INDIRECT_BUFFER;
        if !buffer.usage().contains(usage) {
            return Err(CommandError::MissingUsage("TRANSFER_DST and INDIRECT_BUFFER").into());
        }
        // SAFETY: the caller vouches for the stage.
        let requirements = unsafe { Self::compute_indirect_requirements(desc) }?;
        let fits = offset
            .checked_add(requirements.size)
            .is_some_and(|end| end <= buffer.size());
        if !fits {
            return Err(CommandError::OutOfRange {
                offset,
                size: requirements.size,
                buffer_size: buffer.size(),
            }
            .into());
        }
        let address = buffer.device_address()? + offset;
        if !address.is_multiple_of(requirements.alignment.max(1)) {
            return Err(CommandError::Misaligned("pipeline metadata meets its alignment").into());
        }
        let info = vk::ComputePipelineIndirectBufferInfoNV::default()
            .device_address(address)
            .size(requirements.size);
        let metadata = Metadata {
            info,
            buffer: buffer.clone(),
        };
        // SAFETY: the caller vouches for the stage.
        unsafe { create_compute(desc, Some(metadata)) }
    }

    /// The address generated commands name this pipeline by; only for
    /// pipelines from [`Self::compute_indirect`].
    pub fn indirect_address(&self) -> Result<vk::DeviceAddress, VulkanError> {
        let fns = compute_fns(self.device())?;
        if self.indirect_metadata().is_none() {
            return Err(CommandError::Invalid(
                "only pipelines made with metadata have an indirect address",
            )
            .into());
        }
        let info = vk::PipelineIndirectDeviceAddressInfoNV::default()
            .pipeline_bind_point(vk::PipelineBindPoint::COMPUTE)
            .pipeline(self.raw());
        // SAFETY: the extension is on and the pipeline was made with
        // metadata on this device.
        Ok(unsafe { fns.get_pipeline_indirect_device_address(&info) })
    }
}
