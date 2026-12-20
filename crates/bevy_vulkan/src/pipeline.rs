//! The triangle's graphics pipeline, built for dynamic rendering.

use alloc::sync::Arc;

use ash::vk;
use bevy_log::error;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A graphics pipeline with no vertex buffers or bindings, drawing into one color attachment.
pub struct TrianglePipeline {
    device: Arc<DeviceShared>,
    layout: vk::PipelineLayout,
    /// The pipeline handle.
    pub pipeline: vk::Pipeline,
    /// The color attachment format it was built for.
    pub color_format: vk::Format,
}

impl TrianglePipeline {
    /// Builds the pipeline from a module with `vertex` and `fragment` entry points.
    pub fn new(
        device: &Arc<DeviceShared>,
        module: vk::ShaderModule,
        color_format: vk::Format,
    ) -> Result<Self, VulkanError> {
        // SAFETY: an empty layout on a live device.
        let layout = unsafe {
            device
                .device
                .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)
        }
        .during("vkCreatePipelineLayout")?;
        let pipeline = create_pipeline(&device.device, module, layout, color_format);
        match pipeline {
            Ok(pipeline) => Ok(Self {
                device: device.clone(),
                layout,
                pipeline,
                color_format,
            }),
            Err(error) => {
                // SAFETY: the layout is unused, since pipeline creation failed.
                unsafe { device.device.destroy_pipeline_layout(layout, None) };
                Err(error)
            }
        }
    }
}

impl Drop for TrianglePipeline {
    fn drop(&mut self) {
        // SAFETY: waiting for idle guarantees no submitted command buffer still uses
        // the pipeline. A replaced or torn-down pipeline may be referenced by frames
        // still in flight, so its owner cannot promise that by itself.
        unsafe {
            if let Err(result) = self.device.device.device_wait_idle() {
                error!("vkDeviceWaitIdle failed before pipeline destruction: {result}");
            }
            self.device.device.destroy_pipeline(self.pipeline, None);
            self.device
                .device
                .destroy_pipeline_layout(self.layout, None);
        }
    }
}

fn create_pipeline(
    device: &ash::Device,
    module: vk::ShaderModule,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline, VulkanError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(c"vertex"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(c"fragment"),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend =
        vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let color_formats = [color_format];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

    let create_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);
    // SAFETY: all state structs are locals that outlive the call; the module has
    // the named entry points (checked by naga when it was compiled).
    let pipelines = unsafe {
        device.create_graphics_pipelines(vk::PipelineCache::null(), &[create_info], None)
    }
    .map_err(|(_, result)| result)
    .during("vkCreateGraphicsPipelines")?;
    Ok(pipelines[0])
}
