//! What a graphics pipeline is made from. Plain data; no Vulkan calls.
//! States that Vulkan chains through pointers are described here by value
//! and built into create infos when the pipeline is made.

use alloc::sync::Arc;

use ash::vk;

use super::{PipelineCache, ShaderStage, ViewportExtras};
use crate::descriptor::PipelineLayout;
use crate::render_pass::RenderPass;
use crate::shading_rate::{EnumShadingRate, FragmentShadingRate, ShadingRateImageState};

/// Vertex buffers and the attributes read from them.
#[derive(Clone, Copy, Debug, Default)]
pub struct VertexInput<'a> {
    /// One entry per vertex buffer binding.
    pub bindings: &'a [vk::VertexInputBindingDescription],
    /// One entry per shader input location.
    pub attributes: &'a [vk::VertexInputAttributeDescription],
}

/// How vertices assemble into primitives.
#[derive(Clone, Copy, Debug)]
pub struct Primitive {
    /// The topology.
    pub topology: vk::PrimitiveTopology,
    /// Whether the all-ones index restarts strips and fans.
    pub restart: bool,
}

impl Default for Primitive {
    fn default() -> Self {
        Self {
            topology: vk::PrimitiveTopology::TRIANGLE_LIST,
            restart: false,
        }
    }
}

/// How patches are tessellated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tessellation {
    /// Control points per patch, up to `maxTessellationPatchSize`.
    pub patch_control_points: u32,
    /// Where the tessellation domain's origin is.
    pub domain_origin: vk::TessellationDomainOrigin,
}

impl Tessellation {
    /// Patches of `patch_control_points`, with the domain's origin at the
    /// upper left as Vulkan defaults.
    pub fn new(patch_control_points: u32) -> Self {
        Self {
            patch_control_points,
            domain_origin: vk::TessellationDomainOrigin::UPPER_LEFT,
        }
    }
}

/// A constant depth offset, and one scaled by the primitive's slope.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DepthBias {
    /// The constant factor.
    pub constant: f32,
    /// The largest bias applied, or 0 for no clamp (`depthBiasClamp`).
    pub clamp: f32,
    /// The slope factor.
    pub slope: f32,
}

/// Rasterization state.
#[derive(Clone, Copy, Debug)]
pub struct Rasterization {
    /// Fill, line or point (`fillModeNonSolid` for the last two), or
    /// rectangles (`VK_NV_fill_rectangle`).
    pub polygon_mode: vk::PolygonMode,
    /// Faces culled.
    pub cull_mode: vk::CullModeFlags,
    /// Which winding faces front.
    pub front_face: vk::FrontFace,
    /// Clamp depth instead of clipping (`depthClamp`).
    pub depth_clamp: bool,
    /// A depth bias, if any.
    pub depth_bias: Option<DepthBias>,
    /// Line width; other than 1 needs `wideLines`.
    pub line_width: f32,
}

impl Default for Rasterization {
    fn default() -> Self {
        Self {
            polygon_mode: vk::PolygonMode::FILL,
            cull_mode: vk::CullModeFlags::NONE,
            front_face: vk::FrontFace::COUNTER_CLOCKWISE,
            depth_clamp: false,
            depth_bias: None,
            line_width: 1.0,
        }
    }
}

/// Multisample state.
#[derive(Clone, Copy, Debug)]
pub struct Multisample {
    /// Samples per pixel; one bit.
    pub samples: vk::SampleCountFlags,
    /// Shade at least this fraction of samples separately
    /// (`sampleRateShading`).
    pub min_sample_shading: Option<f32>,
    /// Which samples are written; bit `n` is sample `n`.
    pub sample_mask: u64,
    /// Derive coverage from the first output's alpha.
    pub alpha_to_coverage: bool,
    /// Replace alpha with one after coverage (`alphaToOne`).
    pub alpha_to_one: bool,
}

impl Default for Multisample {
    fn default() -> Self {
        Self {
            samples: vk::SampleCountFlags::TYPE_1,
            min_sample_shading: None,
            sample_mask: u64::MAX,
            alpha_to_coverage: false,
            alpha_to_one: false,
        }
    }
}

/// Depth and stencil tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct DepthStencil {
    /// The depth comparison, or `None` to skip the test.
    pub depth_compare: Option<vk::CompareOp>,
    /// Whether passing fragments write depth.
    pub depth_write: bool,
    /// Stencil operations for front and back faces, or `None` to skip.
    pub stencil: Option<(vk::StencilOpState, vk::StencilOpState)>,
    /// Discard fragments whose stored depth is outside this range
    /// (`depthBounds`).
    pub depth_bounds: Option<(f32, f32)>,
}

/// One color attachment's format, blending and write mask.
#[derive(Clone, Copy, Debug)]
pub struct ColorTarget {
    /// The attachment's format.
    pub format: vk::Format,
    /// The blend, or `None` to write the shader's output unblended.
    pub blend: Option<Blend>,
    /// Which components are written.
    pub write_mask: vk::ColorComponentFlags,
}

impl ColorTarget {
    /// An unblended target of `format` writing every component.
    pub fn new(format: vk::Format) -> Self {
        Self {
            format,
            blend: None,
            write_mask: vk::ColorComponentFlags::RGBA,
        }
    }
}

/// Blending for color and alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blend {
    /// Color channels.
    pub color: BlendComponent,
    /// The alpha channel.
    pub alpha: BlendComponent,
}

/// One blend equation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlendComponent {
    /// Factor on the shader's output.
    pub src: vk::BlendFactor,
    /// Factor on the attachment's value.
    pub dst: vk::BlendFactor,
    /// How the two combine. Advanced operations need
    /// `VK_EXT_blend_operation_advanced`, and the same one for alpha.
    pub op: vk::BlendOp,
}

/// The attachments a pipeline renders to, and how colors combine.
#[derive(Clone, Copy, Debug, Default)]
pub struct Targets<'a> {
    /// Color attachments, by location.
    pub colors: &'a [ColorTarget],
    /// The depth attachment's format, or `UNDEFINED` for none.
    pub depth_format: vk::Format,
    /// The stencil attachment's format, or `UNDEFINED` for none.
    pub stencil_format: vk::Format,
    /// A logic op in place of blending (`logicOp`).
    pub logic_op: Option<vk::LogicOp>,
    /// Views rendered with multiview, as a bit mask; 0 for none.
    pub view_mask: u32,
}

/// A graphics pipeline's shaders and fixed-function state. Viewports and
/// scissors are always dynamic; `dynamic_states` adds more.
#[derive(Clone, Copy, Debug)]
pub struct GraphicsState<'a> {
    /// The shader stages; one vertex stage, at most one of each other.
    pub stages: &'a [ShaderStage<'a>],
    /// Vertex buffers and attributes.
    pub vertex_input: VertexInput<'a>,
    /// Primitive assembly.
    pub primitive: Primitive,
    /// Rasterization.
    pub rasterization: Rasterization,
    /// Multisampling.
    pub multisample: Multisample,
    /// Depth and stencil tests.
    pub depth_stencil: DepthStencil,
    /// Attachments and blending.
    pub targets: Targets<'a>,
    /// Viewports, and scissors, the pipeline uses (`multiViewport` past 1).
    pub viewport_count: u32,
    /// Further core states set while recording instead.
    pub dynamic_states: &'a [vk::DynamicState],
    /// Discard rectangles, W scaling and exclusive scissors.
    pub viewport_extras: ViewportExtras<'a>,
    /// Tessellation state, for pipelines with tessellation stages.
    pub tessellation: Option<Tessellation>,
    /// The fragment shading rate, unless it is dynamic or one fragment
    /// per pixel.
    pub shading_rate: Option<FragmentShadingRate>,
    /// An NVIDIA enum shading rate, in place of `shading_rate`.
    pub shading_rate_enum: Option<EnumShadingRate>,
    /// How the pipeline reads an NVIDIA shading rate image.
    pub shading_rate_image: Option<ShadingRateImageState<'a>>,
    /// More shader groups after `stages`, each with the same kinds of
    /// stage, for generated commands or
    /// [`crate::commands::CommandRecorder::bind_pipeline_shader_group`]
    /// to pick; needs `deviceGeneratedCommands`.
    pub shader_groups: &'a [&'a [ShaderStage<'a>]],
}

impl<'a> GraphicsState<'a> {
    /// `stages` rendering into `targets` with default state: filled
    /// triangle lists, no culling, one sample, no depth or stencil tests.
    pub fn new(stages: &'a [ShaderStage<'a>], targets: Targets<'a>) -> Self {
        Self {
            stages,
            vertex_input: VertexInput::default(),
            primitive: Primitive::default(),
            rasterization: Rasterization::default(),
            multisample: Multisample::default(),
            depth_stencil: DepthStencil::default(),
            targets,
            viewport_count: 1,
            dynamic_states: &[],
            viewport_extras: ViewportExtras::default(),
            tessellation: None,
            shading_rate: None,
            shading_rate_enum: None,
            shading_rate_image: None,
            shader_groups: &[],
        }
    }
}

/// What a graphics pipeline is made from.
#[derive(Clone, Copy, Debug)]
pub struct GraphicsPipelineDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The layout.
    pub layout: &'a Arc<PipelineLayout>,
    /// Shaders and fixed-function state.
    pub state: GraphicsState<'a>,
    /// A cache to look in and add to.
    pub cache: Option<&'a PipelineCache>,
    /// Create flags, as for compute pipelines.
    pub flags: vk::PipelineCreateFlags2KHR,
    /// The render pass subpass the pipeline draws in, or `None` for
    /// dynamic rendering into the state's targets.
    pub subpass: Option<Subpass<'a>>,
}

impl<'a> GraphicsPipelineDesc<'a> {
    /// A pipeline with `state`, uncached and without flags.
    pub fn new(name: &'a str, layout: &'a Arc<PipelineLayout>, state: GraphicsState<'a>) -> Self {
        Self {
            name,
            layout,
            state,
            cache: None,
            flags: vk::PipelineCreateFlags2KHR::empty(),
            subpass: None,
        }
    }

    /// How many color attachments it draws to, or 0 without `parts` that do.
    pub(super) fn color_count(&self, parts: vk::GraphicsPipelineLibraryFlagsEXT) -> u32 {
        if !parts.contains(vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_OUTPUT_INTERFACE) {
            return 0;
        }
        // The formats of a subpass are in its render pass.
        let is_used = |target: &&ColorTarget| {
            self.subpass.is_some() || target.format != vk::Format::UNDEFINED
        };
        let used = self.state.targets.colors.iter().filter(is_used).count();
        u32::try_from(used).unwrap_or(u32::MAX)
    }
}

/// A subpass of a render pass. A pipeline made for it blends one color per
/// color attachment of the subpass, and takes the subpass's view mask.
#[derive(Clone, Copy, Debug)]
pub struct Subpass<'a> {
    /// The render pass.
    pub render_pass: &'a Arc<RenderPass>,
    /// The subpass's index in it.
    pub index: u32,
}
