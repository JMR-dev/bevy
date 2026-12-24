//! Shader modules, pipelines and the pipeline cache.

#[expect(
    unsafe_code,
    reason = "creates, reads, merges and destroys pipeline caches"
)]
mod cache;
#[cfg(test)]
#[expect(unsafe_code, reason = "vouches for the cache files the tests write")]
mod cache_tests;
#[expect(unsafe_code, reason = "creates compute pipelines")]
mod compute;
#[expect(
    unsafe_code,
    reason = "queries pipeline metadata for generated commands"
)]
mod compute_indirect;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes descriptor sets and records dispatches")]
pub(crate) mod compute_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records draws the recorder refuses")]
mod draw_extras_refusal_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records indirect, multi and conditional draws")]
mod draw_extras_tests;
#[cfg(test)]
mod dynamic_eds3_clip_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records draws with extended dynamic state")]
mod dynamic_eds3_tests;
mod dynamic_rules;
#[cfg(test)]
mod dynamic_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records draws with dynamic state")]
mod dynamic_state_tests;
#[cfg(test)]
mod dynamic_vendor_tests;
pub mod envelope;
#[cfg(test)]
mod envelope_tests;
#[expect(unsafe_code, reason = "reads what drivers compiled pipelines into")]
mod executable;
mod flag_rules;
#[cfg(test)]
mod flag_rules_tests;
mod format_rules;
#[cfg(test)]
mod format_rules_tests;
#[expect(unsafe_code, reason = "creates graphics pipelines")]
mod graphics;
mod graphics_check;
#[cfg(test)]
mod graphics_check_tests;
mod graphics_desc;
#[cfg(test)]
#[expect(unsafe_code, reason = "records rendering, draws and copies")]
mod graphics_tests;
#[expect(unsafe_code, reason = "asks drivers for shader module identifiers")]
mod identifier;
#[cfg(test)]
mod identifier_library_tests;
#[cfg(test)]
mod introspection_device_tests;
#[cfg(test)]
mod introspection_tests;
#[expect(unsafe_code, reason = "links graphics pipeline libraries")]
mod library;
mod library_parts;
#[cfg(test)]
mod library_parts_tests;
#[cfg(test)]
mod library_tests;
mod link_rules;
#[cfg(test)]
mod link_rules_tests;
mod mesh;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records mesh draws, queries and readback copies"
)]
mod mesh_device_tests;
#[cfg(test)]
mod mesh_tests;
mod mode_rules;
#[cfg(test)]
mod mode_rules_tests;
#[cfg(test)]
mod multiview_device_tests;
#[expect(unsafe_code, reason = "destroys pipelines")]
mod object;
#[cfg(test)]
mod other_device_tests;
#[expect(unsafe_code, reason = "reads ray tracing pipelines' group handles")]
mod ray_tracing;
#[expect(unsafe_code, reason = "creates ray tracing pipelines and libraries")]
mod ray_tracing_create;
#[expect(unsafe_code, reason = "has callers vouch for a library's stages")]
mod ray_tracing_library;
#[cfg(test)]
#[expect(unsafe_code, reason = "asks for pipelines of stages without code")]
mod resource_device_tests;
#[expect(unsafe_code, reason = "creates and destroys shader modules")]
mod shader;
mod shader_groups;
mod shading_rate_state;
#[expect(unsafe_code, reason = "has callers vouch for inline SPIR-V")]
mod stage;
#[cfg(test)]
mod stage_tests;
mod state_rules;
#[cfg(test)]
mod state_rules_tests;
mod tessellation;
#[cfg(test)]
mod tessellation_device_tests;
#[cfg(test)]
mod tessellation_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "vouches for the test shaders")]
pub(crate) mod test_modules;
#[cfg(test)]
#[expect(unsafe_code, reason = "vouches for the shaders tests pair")]
pub(crate) mod test_pipelines;
#[cfg(test)]
#[expect(unsafe_code, reason = "records transform feedback captures and draws")]
mod transform_feedback_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records rendering and readback copies")]
pub(crate) mod triangle_scene;
mod viewport_extras;
#[cfg(test)]
mod viewport_extras_tests;

pub use self::cache::{LoadOutcome, PipelineCache, PipelineCacheError};
pub use self::compute::ComputePipelineDesc;
pub(crate) use self::compute_indirect::compute_fns;
pub use self::envelope::{CacheIdentity, EnvelopeError};
pub use self::executable::{
    ExecutableStatistic, InternalRepresentation, PipelineExecutable, StatisticValue,
};
pub(crate) use self::format_rules::check_attribute_formats;
pub(crate) use self::graphics_check::check_vertex_input;
pub use self::graphics_check::GraphicsLimits;
pub use self::graphics_desc::{
    Blend, BlendComponent, ColorTarget, DepthBias, DepthStencil, GraphicsPipelineDesc,
    GraphicsState, Multisample, Primitive, Rasterization, Subpass, Targets, Tessellation,
    VertexInput,
};
pub use self::identifier::ShaderModuleIdentifier;
pub use self::library::{LinkDesc, PipelineLibrary};
pub use self::library_parts::ALL_PARTS;
pub(crate) use self::mode_rules::{has_blend, is_basic_blend, polygon_mode_need, PolygonNeed};
pub use self::object::Pipeline;
pub use self::ray_tracing::{Deferral, RayTracingPipelineDesc};
pub use self::ray_tracing_library::RayTracingLibrary;
pub use self::shader::ShaderModule;
pub use self::stage::{
    check_spirv, spirv_words, split_flags, ShaderCode, ShaderStage, Specialization,
};
pub use self::state_rules::MultiviewLimits;
pub use self::viewport_extras::{ViewportExtraLimits, ViewportExtras};

/// Why a shader module or pipeline couldn't be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PipelineError {
    /// The code isn't SPIR-V.
    #[error("invalid SPIR-V: {0}")]
    InvalidSpirv(&'static str),
    /// The driver can't use a shader binary, from another device or driver
    /// version; make the shader from SPIR-V instead.
    #[error("the driver can't use this shader binary")]
    IncompatibleBinary,
    /// The request needs a device extension that isn't enabled.
    #[error("this needs {0} enabled")]
    NeedsExtension(&'static str),
    /// The request needs a feature that isn't enabled.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// The pipeline wasn't in the cache, and the request said not to
    /// compile it.
    #[error("the pipeline needs compiling, which the request ruled out")]
    CompileRequired,
    /// A value is over a device limit.
    #[error("{value} is over {what} ({max})")]
    Limit {
        /// The limit.
        what: &'static str,
        /// The value asked for.
        value: u32,
        /// The device's limit.
        max: u32,
    },
    /// The description breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
}
