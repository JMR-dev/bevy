//! What the pipeline cache holds, sorted into what a test asks about.

use bevy_asset::Handle;
use bevy_render::render_resource::{
    CachedPipeline, CachedPipelineState, PipelineCache, PipelineDescriptor,
};
use bevy_shader::{Shader, ShaderCacheError, ShaderDefVal};

use crate::failure::Problem;

/// The pipelines of the cache by how far they are.
pub(crate) struct PipelineStates {
    /// How many pipelines the cache has taken in. One that was asked for during
    /// the last render pass isn't counted before the next frame.
    pub(crate) count: usize,
    /// The labels of the pipelines that are created and usable.
    pub(crate) ready: Vec<String>,
    /// The pipelines that the cache will try again, each with the reason.
    pub(crate) waiting: Vec<String>,
    /// The pipelines that the cache has given up on.
    pub(crate) failed: Vec<Problem>,
}

impl PipelineStates {
    pub(crate) fn of(cache: &PipelineCache) -> Self {
        let mut states = Self {
            count: 0,
            ready: Vec::new(),
            waiting: Vec::new(),
            failed: Vec::new(),
        };
        for pipeline in cache.pipelines() {
            states.count += 1;
            states.add(pipeline);
        }
        states
    }

    fn add(&mut self, pipeline: &CachedPipeline) {
        let label = label(&pipeline.descriptor);
        match &pipeline.state {
            CachedPipelineState::Ok(_) => self.ready.push(label),
            CachedPipelineState::Queued => self.waiting.push(format!("{label} (queued)")),
            CachedPipelineState::Creating(_) => self.waiting.push(format!("{label} (compiling)")),
            CachedPipelineState::Err(error) if is_retried(error) => {
                self.waiting.push(format!("{label} ({error})"));
            }
            CachedPipelineState::Err(error) => self.failed.push(Problem::Pipeline {
                label,
                error: error.to_string(),
                shaders: stages(&pipeline.descriptor),
            }),
        }
    }
}

/// Whether the cache asks again for a pipeline that failed this way. The list
/// is the one in `PipelineCache::process_pipeline`.
fn is_retried(error: &ShaderCacheError) -> bool {
    match error {
        ShaderCacheError::ShaderNotLoaded(_)
        | ShaderCacheError::ShaderImportNotYetAvailable
        | ShaderCacheError::CompilerUnavailable(_) => true,
        ShaderCacheError::ProcessShaderError(_) | ShaderCacheError::CreateShaderModule(_) => false,
    }
}

fn label(descriptor: &PipelineDescriptor) -> String {
    let label = match descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(descriptor) => &descriptor.label,
        PipelineDescriptor::ComputePipelineDescriptor(descriptor) => &descriptor.label,
        PipelineDescriptor::MeshPipelineDescriptor(descriptor) => &descriptor.label,
    };
    label.as_deref().unwrap_or("<no label>").to_owned()
}

/// Each stage of the pipeline with its shader and the defs that are set for
/// it: what someone needs to find the shader that failed.
fn stages(descriptor: &PipelineDescriptor) -> Vec<String> {
    match descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(descriptor) => {
            let vertex = &descriptor.vertex;
            let fragment = descriptor.fragment.iter();
            core::iter::once(stage("vertex", &vertex.shader, &vertex.shader_defs))
                .chain(
                    fragment
                        .map(|stage_of| stage("fragment", &stage_of.shader, &stage_of.shader_defs)),
                )
                .collect()
        }
        PipelineDescriptor::ComputePipelineDescriptor(descriptor) => {
            vec![stage(
                "compute",
                &descriptor.shader,
                &descriptor.shader_defs,
            )]
        }
        PipelineDescriptor::MeshPipelineDescriptor(descriptor) => {
            let mesh = &descriptor.mesh;
            let task = descriptor.task.iter();
            let fragment = descriptor.fragment.iter();
            task.map(|stage_of| stage("task", &stage_of.shader, &stage_of.shader_defs))
                .chain([stage("mesh", &mesh.shader, &mesh.shader_defs)])
                .chain(
                    fragment
                        .map(|stage_of| stage("fragment", &stage_of.shader, &stage_of.shader_defs)),
                )
                .collect()
        }
    }
}

fn stage(name: &str, shader: &Handle<Shader>, defs: &[ShaderDefVal]) -> String {
    let file = shader
        .path()
        .map_or_else(|| format!("{:?}", shader.id()), ToString::to_string);
    let defs: Vec<String> = defs.iter().filter_map(def_that_is_set).collect();
    format!("{name}: {file} with [{}]", defs.join(", "))
}

fn def_that_is_set(def: &ShaderDefVal) -> Option<String> {
    match def {
        ShaderDefVal::Bool(name, is_set) => is_set.then(|| name.to_string()),
        ShaderDefVal::Int(name, value) => Some(format!("{name} = {value}")),
        ShaderDefVal::UInt(name, value) => Some(format!("{name} = {value}")),
    }
}
