//! Builds RHI pipelines from Bevy's render and compute pipeline descriptors.

use alloc::borrow::Cow;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use bevy_asset::Handle;
use bevy_material::descriptor::{
    BindGroupLayoutDescriptor, ComputePipelineDescriptor, FragmentState, RenderPipelineDescriptor,
};
use bevy_shader::{CachedPipelineId, Shader, ShaderCacheError, ShaderDefVal};
use bevy_vulkan_rhi::descriptor::{PipelineLayout, SetLayoutCache, SetLayoutDesc};
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::pipeline::{
    ComputePipelineDesc, GraphicsPipelineDesc, GraphicsState, Pipeline, ShaderStage, Targets,
};

use crate::adapter::{
    graphics_state, immediate_range, set_layout_desc, vertex_input, AdapterError, DepthFormats,
    StateInput,
};
use crate::binding_check::check_bindings;
use crate::entry_point::{ChosenEntry, EntryPointError};
use crate::interface_check::{
    check_compute, check_render, DeviceRules, InterfaceError, RenderState, SharedLayout,
};
use crate::shader::{CompiledShader, VulkanShaderCache};

/// Why a Bevy pipeline descriptor couldn't become an RHI pipeline.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// A shader isn't loaded yet or failed to compile.
    #[error(transparent)]
    Shader(#[from] ShaderCacheError),
    /// A stage's entry point couldn't be chosen.
    #[error(transparent)]
    EntryPoint(#[from] EntryPointError),
    /// A shader doesn't fit the layout, the state or the other stage.
    #[error(transparent)]
    Interface(#[from] InterfaceError),
    /// The descriptor holds something the adapter can't convert.
    #[error(transparent)]
    Adapter(#[from] AdapterError),
    /// Vulkan refused the layout or pipeline.
    #[error(transparent)]
    Vulkan(#[from] VulkanError),
    /// The descriptor sets `override` constants, which aren't wired up yet.
    #[error("pipeline-overridable constants aren't supported yet")]
    OverridableConstants,
}

/// A stage's shader, as Bevy names it.
struct StageSource<'a> {
    shader: &'a Handle<Shader>,
    defs: &'a [ShaderDefVal],
    entry: Option<&'a str>,
    constants: &'a [(Cow<'static, str>, f64)],
}

/// A pipeline layout, and what it was made from.
struct BuiltLayout {
    layout: Arc<PipelineLayout>,
    sets: Vec<SetLayoutDesc>,
    immediate_size: u32,
}

impl BuiltLayout {
    fn shared(&self) -> SharedLayout<'_> {
        SharedLayout {
            sets: &self.sets,
            immediate_size: self.immediate_size,
        }
    }
}

/// Converts Bevy descriptors, sharing set layouts between pipelines.
pub struct PipelineBuilder {
    device: Arc<DeviceShared>,
    set_layouts: SetLayoutCache,
    depth: DepthFormats,
}

impl PipelineBuilder {
    /// A builder for `device`.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            device: device.clone(),
            set_layouts: SetLayoutCache::new(device),
            depth: DepthFormats::of(device),
        }
    }

    /// The depth formats this builder substitutes for wgpu's.
    pub fn depth_formats(&self) -> &DepthFormats {
        &self.depth
    }

    /// Builds the compute pipeline `id` describes.
    pub fn compute(
        &self,
        shaders: &mut VulkanShaderCache,
        id: CachedPipelineId,
        desc: &ComputePipelineDescriptor,
    ) -> Result<Arc<Pipeline>, BuildError> {
        let name = desc.label.as_deref().unwrap_or("bevy compute pipeline");
        let layout = self.layout(name, &desc.layout, desc.immediate_size)?;
        let source = StageSource {
            shader: &desc.shader,
            defs: &desc.shader_defs,
            entry: desc.entry_point.as_deref(),
            constants: &desc.constants,
        };
        let (module, entry) = compile(shaders, id, &source, naga::ShaderStage::Compute)?;
        let mut stage = ShaderStage::new(vk::ShaderStageFlags::COMPUTE, module.module());
        stage.entry = &entry.name;
        check_compute(&entry.interface, layout.shared(), self.device.limits())?;
        check_bindings(naga::ShaderStage::Compute, &entry.interface, &desc.layout)?;
        let desc = ComputePipelineDesc::new(name, &layout.layout, stage);
        // SAFETY: naga validated the module and has the entry point, and the
        // shader was just checked to fit the layout. There are no
        // specialization constants: naga writes none, and `compile` refuses
        // descriptors that set any.
        Ok(unsafe { Pipeline::compute(&desc) }?)
    }

    /// Builds the render pipeline `id` describes.
    pub fn render(
        &self,
        shaders: &mut VulkanShaderCache,
        id: CachedPipelineId,
        desc: &RenderPipelineDescriptor,
    ) -> Result<Arc<Pipeline>, BuildError> {
        let name = desc.label.as_deref().unwrap_or("bevy render pipeline");
        let layout = self.layout(name, &desc.layout, desc.immediate_size)?;
        let vertex = StageSource {
            shader: &desc.vertex.shader,
            defs: &desc.vertex.shader_defs,
            entry: desc.vertex.entry_point.as_deref(),
            constants: &desc.vertex.constants,
        };
        let vertex = compile(shaders, id, &vertex, naga::ShaderStage::Vertex)?;
        let fragment = desc
            .fragment
            .as_ref()
            .map(|fragment| {
                compile(
                    shaders,
                    id,
                    &fragment_source(fragment),
                    naga::ShaderStage::Fragment,
                )
            })
            .transpose()?;
        let mut stages = Vec::from([stage(vk::ShaderStageFlags::VERTEX, &vertex)]);
        stages.extend(
            fragment
                .as_ref()
                .map(|f| stage(vk::ShaderStageFlags::FRAGMENT, f)),
        );

        let targets = desc.fragment.as_ref().map_or(&[][..], |f| &f.targets);
        let converted = graphics_state(
            &StateInput {
                primitive: desc.primitive,
                depth_stencil: desc.depth_stencil.clone(),
                multisample: desc.multisample,
                targets,
            },
            &self.depth,
        )?;
        let vertex_input = vertex_input(&desc.vertex.buffers)?;
        check_render(
            &vertex.1.interface,
            fragment.as_ref().map(|(_, entry)| &entry.interface),
            layout.shared(),
            &RenderState {
                attributes: &vertex_input.attributes,
                colors: &converted.colors,
                alpha_to_coverage: converted.multisample.alpha_to_coverage,
            },
            &DeviceRules::of(&self.device),
        )?;
        check_bindings(naga::ShaderStage::Vertex, &vertex.1.interface, &desc.layout)?;
        if let Some((_, fragment)) = &fragment {
            check_bindings(
                naga::ShaderStage::Fragment,
                &fragment.interface,
                &desc.layout,
            )?;
        }
        let mut state = GraphicsState::new(
            &stages,
            Targets {
                colors: &converted.colors,
                depth_format: converted.depth_format,
                stencil_format: converted.stencil_format,
                ..Targets::default()
            },
        );
        state.vertex_input.bindings = &vertex_input.bindings;
        state.vertex_input.attributes = &vertex_input.attributes;
        state.primitive = converted.primitive;
        state.rasterization = converted.rasterization;
        state.multisample = converted.multisample;
        state.depth_stencil = converted.depth_stencil;
        state.dynamic_states = &converted.dynamic_states;
        let desc = GraphicsPipelineDesc::new(name, &layout.layout, state);
        // SAFETY: as in `compute`, and the stages were just checked to fit
        // each other and the state.
        Ok(unsafe { Pipeline::graphics(&desc) }?)
    }

    /// A pipeline layout for `groups`, with set layouts from the shared cache.
    fn layout(
        &self,
        name: &str,
        groups: &[BindGroupLayoutDescriptor],
        immediate_size: u32,
    ) -> Result<BuiltLayout, BuildError> {
        let sets = groups
            .iter()
            .map(|group| set_layout_desc(&group.entries, false))
            .collect::<Result<Vec<_>, _>>()?;
        let set_layouts = sets
            .iter()
            .map(|desc| self.set_layouts.get(desc))
            .collect::<Result<Vec<_>, _>>()?;
        let ranges: Vec<_> = immediate_range(immediate_size)?.into_iter().collect();
        Ok(BuiltLayout {
            layout: PipelineLayout::new(&self.device, name, &set_layouts, &ranges)?,
            sets,
            immediate_size,
        })
    }
}

fn fragment_source(fragment: &FragmentState) -> StageSource<'_> {
    StageSource {
        shader: &fragment.shader,
        defs: &fragment.shader_defs,
        entry: fragment.entry_point.as_deref(),
        constants: &fragment.constants,
    }
}

/// The compiled module and chosen entry point for one stage.
fn compile(
    shaders: &mut VulkanShaderCache,
    id: CachedPipelineId,
    source: &StageSource<'_>,
    stage: naga::ShaderStage,
) -> Result<(Arc<CompiledShader>, ChosenEntry), BuildError> {
    if !source.constants.is_empty() {
        return Err(BuildError::OverridableConstants);
    }
    let module = shaders.cache.get(id, source.shader.id(), source.defs)?;
    let entry = module.entry_point(stage, source.entry)?;
    Ok((module, entry))
}

fn stage(
    flags: vk::ShaderStageFlags,
    (module, entry): &(Arc<CompiledShader>, ChosenEntry),
) -> ShaderStage<'_> {
    let mut stage = ShaderStage::new(flags, module.module());
    stage.entry = &entry.name;
    stage
}
