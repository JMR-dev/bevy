//! The triangle's graphics pipeline, built for dynamic rendering.

use alloc::ffi::CString;
use alloc::sync::Arc;

use ash::vk;
use naga::ShaderStage;

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::{VkResultExt, VulkanError};
use bevy_vulkan_rhi::pipeline::ColorTarget;

use crate::interface_check::{check_render, DeviceRules, RenderState, SharedLayout};
use crate::pipeline_builder::BuildError;
use crate::shader::CompiledShader;

/// A graphics pipeline with no vertex buffers or bindings, drawing into one color attachment.
pub struct TrianglePipeline {
    device: Arc<DeviceShared>,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    color_format: vk::Format,
}

impl TrianglePipeline {
    /// Builds the pipeline from the `vertex` and `fragment` entry points
    /// of `shader`, on its device. Refuses a shader without them, or one
    /// that uses descriptors, immediates or vertex buffers.
    pub fn new(shader: &CompiledShader, color_format: vk::Format) -> Result<Self, BuildError> {
        let device = shader.module().device();
        let entries = Entries::of(shader, color_format)?;
        // SAFETY: an empty layout on a live device.
        let layout = unsafe {
            device
                .raw()
                .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)
        }
        .during("vkCreatePipelineLayout")?;
        let pipeline = create_pipeline(device.raw(), &entries, layout, color_format);
        match pipeline {
            Ok(pipeline) => Ok(Self {
                device: device.clone(),
                layout,
                pipeline,
                color_format,
            }),
            Err(error) => {
                // SAFETY: the layout is unused, since pipeline creation failed.
                unsafe { device.raw().destroy_pipeline_layout(layout, None) };
                Err(error.into())
            }
        }
    }

    /// The pipeline handle.
    pub(crate) fn raw(&self) -> vk::Pipeline {
        self.pipeline
    }

    /// The color attachment format it was built for.
    pub fn color_format(&self) -> vk::Format {
        self.color_format
    }
}

/// The triangle's two entry points, checked to fit its pipeline.
struct Entries {
    module: vk::ShaderModule,
    vertex: CString,
    fragment: CString,
}

impl Entries {
    fn of(shader: &CompiledShader, color_format: vk::Format) -> Result<Self, BuildError> {
        let vertex = shader.entry_point(ShaderStage::Vertex, Some("vertex"))?;
        let fragment = shader.entry_point(ShaderStage::Fragment, Some("fragment"))?;
        check_render(
            &vertex.interface,
            Some(&fragment.interface),
            SharedLayout {
                sets: &[],
                immediate_size: 0,
            },
            &RenderState {
                attributes: &[],
                colors: &[ColorTarget::new(color_format)],
                alpha_to_coverage: false,
            },
            &DeviceRules::of(shader.module().device()),
        )?;
        Ok(Self {
            module: shader.module().raw(),
            vertex: vertex.name,
            fragment: fragment.name,
        })
    }
}

impl Drop for TrianglePipeline {
    fn drop(&mut self) {
        // A replaced or torn-down pipeline may be referenced by frames still in
        // flight, so its owner cannot promise they finished by itself.
        if !self.device.is_done_with("the triangle's pipeline") {
            // Vulkan wants the device destroyed after these.
            core::mem::forget(self.device.clone());
            return;
        }
        // SAFETY: the device is idle or lost, so no submitted command buffer still
        // uses the pipeline.
        unsafe {
            self.device.raw().destroy_pipeline(self.pipeline, None);
            self.device.raw().destroy_pipeline_layout(self.layout, None);
        }
    }
}

fn create_pipeline(
    device: &ash::Device,
    entries: &Entries,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline, VulkanError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(entries.module)
            .name(&entries.vertex),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(entries.module)
            .name(&entries.fragment),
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
    // SAFETY: all state structs are locals that outlive the call; the module is
    // from this device, and `Entries` checked its entry points fit the state.
    let pipelines = unsafe {
        device.create_graphics_pipelines(vk::PipelineCache::null(), &[create_info], None)
    }
    .map_err(|(_, result)| result)
    .during("vkCreateGraphicsPipelines")?;
    Ok(pipelines[0])
}
