//! Indirect commands layouts and the memory their preprocessing needs.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::IndirectCommandsTokenTypeNV as Kind;

use super::rules::{
    check_index_types, check_layout, check_state_flags, check_usage, input_size, GeneratedLimits,
    TokenShape,
};
use super::{IndirectCommandsLayoutDesc, Token, TokenKind};
use crate::capabilities::capability::Feature;
use crate::commands::CommandError;
use crate::descriptor::{check_push, PipelineLayout};
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::pipeline::Pipeline;

/// The extension's functions, if it and `deviceGeneratedCommands` are on.
pub(crate) fn generated_fns(
    device: &DeviceShared,
) -> Result<&ash::nv::device_generated_commands::DeviceFn, CommandError> {
    let fns = device
        .extension_fns
        .device_generated_commands
        .as_ref()
        .map(ash::nv::device_generated_commands::Device::fp)
        .ok_or(CommandError::NeedsExtension(
            "VK_NV_device_generated_commands",
        ))?;
    feature(device, Feature::DEVICE_GENERATED_COMMANDS)?;
    Ok(fns)
}

fn feature(device: &DeviceShared, feature: Feature) -> Result<(), CommandError> {
    if device.has(feature) {
        Ok(())
    } else {
        Err(CommandError::FeatureNotEnabled(feature.name()))
    }
}

impl GeneratedLimits {
    /// The device's limits; zero when the extension is off.
    pub(crate) fn of_device(device: &DeviceShared) -> Self {
        let properties = extension_properties::<
            vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV,
        >(device, ash::nv::device_generated_commands::NAME)
        .unwrap_or_default();
        Self::of(&properties)
    }
}

/// A layout of the tokens each generated sequence runs.
#[derive(Debug)]
pub struct IndirectCommandsLayout {
    raw: vk::IndirectCommandsLayoutNV,
    bind_point: vk::PipelineBindPoint,
    usage: vk::IndirectCommandsLayoutUsageFlagsNV,
    strides: Vec<u32>,
    first_kind: Kind,
    action: Kind,
    /// The layouts its push constant tokens name.
    push_layouts: Vec<Arc<PipelineLayout>>,
    device: Arc<DeviceShared>,
}

impl IndirectCommandsLayout {
    /// Checks and makes a layout. Compute layouts need
    /// `deviceGeneratedCompute`, and pipeline tokens
    /// `deviceGeneratedComputePipelines`.
    pub fn new(
        device: &Arc<DeviceShared>,
        desc: &IndirectCommandsLayoutDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        let fns = generated_fns(device)?;
        check_desc(device, desc)?;
        let raw_tokens: Vec<_> = desc.tokens.iter().map(raw_token).collect();
        let info = vk::IndirectCommandsLayoutCreateInfoNV::default()
            .flags(desc.usage)
            .pipeline_bind_point(desc.bind_point)
            .tokens(&raw_tokens)
            .stream_strides(desc.strides);
        let mut raw = vk::IndirectCommandsLayoutNV::null();
        // SAFETY: the extension is on, the description checked, and the
        // tokens' layouts alive; `raw` is a valid output.
        unsafe {
            (fns.create_indirect_commands_layout_nv)(
                device.raw().handle(),
                &info,
                core::ptr::null(),
                &mut raw,
            )
        }
        .result()
        .during("vkCreateIndirectCommandsLayoutNV")?;
        let layout = Arc::new(Self {
            raw,
            bind_point: desc.bind_point,
            usage: desc.usage,
            strides: desc.strides.to_vec(),
            first_kind: raw_tokens[0].token_type,
            action: raw_tokens[raw_tokens.len() - 1].token_type,
            push_layouts: push_layouts(desc.tokens),
            device: device.clone(),
        });
        // SAFETY: the layout was just made on this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(layout)
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::IndirectCommandsLayoutNV {
        self.raw
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Graphics or compute.
    pub fn bind_point(&self) -> vk::PipelineBindPoint {
        self.bind_point
    }

    /// The usage it was made with.
    pub fn usage(&self) -> vk::IndirectCommandsLayoutUsageFlagsNV {
        self.usage
    }

    /// Each stream's bytes per sequence.
    pub fn strides(&self) -> &[u32] {
        &self.strides
    }

    /// Whether sequences pick a shader group of the bound pipeline.
    pub fn binds_shader_groups(&self) -> bool {
        self.first_kind == Kind::SHADER_GROUP
    }

    /// Whether sequences bind compute pipelines themselves.
    pub fn binds_pipelines(&self) -> bool {
        self.first_kind == Kind::PIPELINE
    }

    /// Whether sequences draw with mesh shaders, NVIDIA's or EXT's.
    pub(crate) fn draws_meshes(&self) -> bool {
        [Kind::DRAW_TASKS, Kind::DRAW_MESH_TASKS].contains(&self.action)
    }

    /// Checks `pipeline` is one this layout's sequences can run with: none
    /// if they bind pipelines themselves, else one of its bind point, with
    /// the metadata, shader groups and pipeline layout its tokens use.
    pub(crate) fn check_pipeline(&self, pipeline: Option<&Pipeline>) -> Result<(), CommandError> {
        if self.binds_pipelines() == pipeline.is_some() {
            return Err(CommandError::Invalid(
                "only layouts that bind pipelines take no pipeline",
            ));
        }
        let Some(pipeline) = pipeline else {
            return Ok(());
        };
        if pipeline.bind_point() != self.bind_point {
            return Err(CommandError::Invalid(
                "the pipeline's bind point is the layout's",
            ));
        }
        if self.binds_shader_groups() && !has_shader_groups(pipeline) {
            return Err(CommandError::Invalid(
                "shader group tokens need a pipeline made with shader groups",
            ));
        }
        let dispatches = self.bind_point == vk::PipelineBindPoint::COMPUTE;
        if dispatches && pipeline.indirect_metadata().is_none() {
            return Err(CommandError::Invalid(
                "generated dispatches need a pipeline made with metadata",
            ));
        }
        let pushes_match = self
            .push_layouts
            .iter()
            .all(|layout| Arc::ptr_eq(layout, pipeline.layout()));
        if !pushes_match {
            return Err(CommandError::Invalid(
                "the pipeline's layout is the one push constant tokens name",
            ));
        }
        Ok(())
    }

    /// The preprocess memory up to `max_sequences` sequences need with
    /// `pipeline`, which is `None` for layouts that bind pipelines.
    pub fn memory_requirements(
        &self,
        pipeline: Option<&Pipeline>,
        max_sequences: u32,
    ) -> Result<vk::MemoryRequirements, VulkanError> {
        let fns = generated_fns(&self.device)?;
        let limit = extension_properties::<vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV>(
            &self.device,
            ash::nv::device_generated_commands::NAME,
        )
        .map_or(0, |properties| properties.max_indirect_sequence_count);
        if max_sequences > limit {
            return Err(CommandError::OverLimit {
                what: "maxIndirectSequenceCount",
                value: max_sequences,
                max: limit,
            }
            .into());
        }
        if let Some(pipeline) = pipeline {
            pipeline.require_on(&self.device)?;
        }
        self.check_pipeline(pipeline)?;
        let raw_pipeline = pipeline.map_or(vk::Pipeline::null(), Pipeline::raw);
        let info = vk::GeneratedCommandsMemoryRequirementsInfoNV::default()
            .pipeline_bind_point(self.bind_point)
            .pipeline(raw_pipeline)
            .indirect_commands_layout(self.raw)
            .max_sequences_count(max_sequences);
        let mut requirements = vk::MemoryRequirements2::default();
        // SAFETY: the extension is on, and the layout and pipeline are
        // alive on this device.
        unsafe {
            (fns.get_generated_commands_memory_requirements_nv)(
                self.device.raw().handle(),
                &info,
                &mut requirements,
            );
        }
        Ok(requirements.memory_requirements)
    }
}

impl Drop for IndirectCommandsLayout {
    fn drop(&mut self) {
        if let Ok(fns) = generated_fns(&self.device) {
            // SAFETY: the last `Arc` is gone, and lists retain the layouts
            // they record, so nothing uses it.
            unsafe {
                (fns.destroy_indirect_commands_layout_nv)(
                    self.device.raw().handle(),
                    self.raw,
                    core::ptr::null(),
                );
            }
        }
    }
}

/// Whether `pipeline` is a graphics pipeline made with shader groups.
pub(crate) fn has_shader_groups(pipeline: &Pipeline) -> bool {
    pipeline.bind_point() == vk::PipelineBindPoint::GRAPHICS
        && pipeline
            .flags()
            .contains(vk::PipelineCreateFlags2KHR::INDIRECT_BINDABLE_NV)
        && pipeline.group_count() > 1
}

fn check_desc(
    device: &DeviceShared,
    desc: &IndirectCommandsLayoutDesc<'_>,
) -> Result<(), VulkanError> {
    check_usage(desc.usage)?;
    if desc.bind_point == vk::PipelineBindPoint::COMPUTE {
        feature(device, Feature::DEVICE_GENERATED_COMPUTE)?;
    }
    let shapes: Vec<_> = desc.tokens.iter().map(shape).collect();
    if shapes.iter().any(|token| token.kind == Kind::PIPELINE) {
        feature(device, Feature::DEVICE_GENERATED_COMPUTE_PIPELINES)?;
    }
    check_layout(
        desc.bind_point,
        &shapes,
        desc.strides,
        &GeneratedLimits::of_device(device),
    )?;
    desc.tokens
        .iter()
        .try_for_each(|token| check_contents(device, &token.kind))
}

/// Checks what a token of `kind` holds, and that the device enables what
/// it needs.
fn check_contents(device: &DeviceShared, kind: &TokenKind<'_>) -> Result<(), VulkanError> {
    match *kind {
        TokenKind::PushConstant {
            layout,
            stages,
            offset,
            size,
        } => {
            layout.require_on(device)?;
            check_push(layout.push_constant_ranges(), stages, offset, size)?;
        }
        TokenKind::StateFlags(flags) => check_state_flags(flags)?,
        TokenKind::IndexBuffer {
            index_types,
            values,
        } => {
            if index_types.len() != values.len() {
                return Err(CommandError::Invalid("each mapped index type has one value").into());
            }
            let bytes = device.has(Feature::INDEX_TYPE_UINT8);
            check_index_types(index_types, bytes)?;
        }
        TokenKind::VertexBuffer { binding, .. } => check_binding(device, binding)?,
        // The token's value comes with this extension.
        TokenKind::DrawMeshTasks if device.extension_fns.mesh_shader.is_none() => {
            return Err(CommandError::NeedsExtension("VK_EXT_mesh_shader").into());
        }
        TokenKind::ShaderGroup
        | TokenKind::DrawIndexed
        | TokenKind::Draw
        | TokenKind::DrawTasks
        | TokenKind::DrawMeshTasks
        | TokenKind::Pipeline
        | TokenKind::Dispatch => {}
    }
    Ok(())
}

fn check_binding(device: &DeviceShared, binding: u32) -> Result<(), CommandError> {
    let bindings = device.limits().max_vertex_input_bindings;
    if binding >= bindings {
        return Err(CommandError::OverLimit {
            what: "maxVertexInputBindings",
            value: binding,
            max: bindings.saturating_sub(1),
        });
    }
    Ok(())
}

fn kind(kind: &TokenKind<'_>) -> Kind {
    match kind {
        TokenKind::ShaderGroup => Kind::SHADER_GROUP,
        TokenKind::StateFlags(_) => Kind::STATE_FLAGS,
        TokenKind::IndexBuffer { .. } => Kind::INDEX_BUFFER,
        TokenKind::VertexBuffer { .. } => Kind::VERTEX_BUFFER,
        TokenKind::PushConstant { .. } => Kind::PUSH_CONSTANT,
        TokenKind::DrawIndexed => Kind::DRAW_INDEXED,
        TokenKind::Draw => Kind::DRAW,
        TokenKind::DrawTasks => Kind::DRAW_TASKS,
        TokenKind::DrawMeshTasks => Kind::DRAW_MESH_TASKS,
        TokenKind::Pipeline => Kind::PIPELINE,
        TokenKind::Dispatch => Kind::DISPATCH,
    }
}

fn shape(token: &Token<'_>) -> TokenShape {
    let push_size = match token.kind {
        TokenKind::PushConstant { size, .. } => size,
        _ => 0,
    };
    let kind = kind(&token.kind);
    TokenShape {
        kind,
        stream: token.stream,
        offset: token.offset,
        size: input_size(kind, push_size),
    }
}

fn raw_token<'a>(token: &Token<'a>) -> vk::IndirectCommandsLayoutTokenNV<'a> {
    let base = vk::IndirectCommandsLayoutTokenNV::default()
        .token_type(kind(&token.kind))
        .stream(token.stream)
        .offset(token.offset);
    match token.kind {
        TokenKind::StateFlags(flags) => base.indirect_state_flags(flags),
        TokenKind::IndexBuffer {
            index_types,
            values,
        } => base.index_types(index_types).index_type_values(values),
        TokenKind::VertexBuffer {
            binding,
            dynamic_stride,
        } => base
            .vertex_binding_unit(binding)
            .vertex_dynamic_stride(dynamic_stride),
        TokenKind::PushConstant {
            layout,
            stages,
            offset,
            size,
        } => base
            .pushconstant_pipeline_layout(layout.raw())
            .pushconstant_shader_stage_flags(stages)
            .pushconstant_offset(offset)
            .pushconstant_size(size),
        _ => base,
    }
}

fn push_layouts(tokens: &[Token<'_>]) -> Vec<Arc<PipelineLayout>> {
    tokens
        .iter()
        .filter_map(|token| match token.kind {
            TokenKind::PushConstant { layout, .. } => Some(layout.clone()),
            _ => None,
        })
        .collect()
}
