//! Graphics pipeline libraries (`VK_EXT_graphics_pipeline_library`): parts
//! of a graphics pipeline made ahead, then linked into one quickly.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::flag_rules::PipelineKind;
use super::graphics::create_graphics;
use super::library_parts::{check_library_parts, check_link_parts};
use super::link_rules::{check_link_flags, check_link_states, LinkState};
use super::object::{check_flags, take_one, PipelineTraits};
use super::stage::check_identifier_libraries;
use super::state_rules::any_dynamic_topology;
use super::{GraphicsPipelineDesc, Pipeline, PipelineCache, PipelineError};
use crate::capabilities::capability::Feature;
use crate::descriptor::PipelineLayout;
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::render_pass::RenderPass;

/// Some parts of a graphics pipeline, to link with the others. It can't
/// be bound, only linked.
#[derive(Debug)]
pub struct PipelineLibrary {
    pipeline: Arc<Pipeline>,
    parts: Parts,
    /// What the libraries it links with must agree with.
    shared: LinkState,
    /// The render pass it was made for, if any.
    render_pass: Option<Arc<RenderPass>>,
}

impl PipelineLibrary {
    /// A library holding `parts` of `desc`: only those parts' stages and
    /// dynamic states are used. Needs `graphicsPipelineLibrary`; with
    /// `RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT` it can be linked with
    /// optimization.
    ///
    /// # Safety
    ///
    /// As for [`Pipeline::graphics`], for the stages and state of `parts`.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{GraphicsPipelineDesc, PipelineLibrary, ALL_PARTS};
    /// # fn make(desc: &GraphicsPipelineDesc<'_>) {
    /// PipelineLibrary::new(desc, ALL_PARTS);
    /// # }
    /// ```
    pub unsafe fn new(
        desc: &GraphicsPipelineDesc<'_>,
        parts: Parts,
    ) -> Result<Arc<Self>, VulkanError> {
        require_library_support(desc.layout.device())?;
        check_library_parts(parts)?;
        // SAFETY: the caller vouches for the stages.
        let pipeline = unsafe { create_graphics(desc, Some(parts)) }?;
        let shared = LinkState::new(desc, parts, any_dynamic_topology(desc.layout.device()));
        Ok(Arc::new(Self {
            pipeline,
            parts,
            shared,
            render_pass: desc.subpass.map(|subpass| subpass.render_pass.clone()),
        }))
    }

    /// The parts it holds.
    pub fn parts(&self) -> Parts {
        self.parts
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::Pipeline {
        self.pipeline.raw()
    }

    /// The states its parts leave to recording.
    pub fn dynamic_states(&self) -> &[vk::DynamicState] {
        self.pipeline.dynamic_states()
    }
}

/// What linking libraries into a pipeline takes.
#[derive(Clone, Copy, Debug)]
pub struct LinkDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The layout every library was made with.
    pub layout: &'a Arc<PipelineLayout>,
    /// Libraries holding every part exactly once.
    pub libraries: &'a [&'a Arc<PipelineLibrary>],
    /// A cache to look in and add to.
    pub cache: Option<&'a PipelineCache>,
    /// Create flags; `LINK_TIME_OPTIMIZATION_EXT` needs every library made
    /// with `RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT`. Libraries of stages
    /// named by identifier need `FAIL_ON_PIPELINE_COMPILE_REQUIRED`.
    pub flags: vk::PipelineCreateFlags2KHR,
}

impl Pipeline {
    /// A graphics pipeline linked from libraries, which it keeps alive.
    /// Its dynamic states are those of its libraries.
    ///
    /// # Safety
    ///
    /// The libraries' stages must fit each other and the state, as for
    /// [`Self::graphics`].
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{LinkDesc, Pipeline};
    /// # fn make(desc: &LinkDesc<'_>) {
    /// Pipeline::link(desc);
    /// # }
    /// ```
    pub unsafe fn link(desc: &LinkDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        let device = desc.layout.device();
        require_library_support(device)?;
        let mut flags = check_flags(desc.layout, PipelineKind::Graphics, desc.flags, F::empty())?;
        check_link(desc, flags.all)?;
        // Only now do a fragment shader and its attachments come together.
        for fragment in desc.libraries {
            for output in desc.libraries {
                desc.layout
                    .require_resources_for(fragment.shared.stages, output.shared.colors)?;
            }
        }
        let raw: Vec<vk::Pipeline> = desc.libraries.iter().map(|library| library.raw()).collect();
        let mut libraries = vk::PipelineLibraryCreateInfoKHR::default().libraries(&raw);
        let mut info = vk::GraphicsPipelineCreateInfo::default()
            .flags(flags.legacy)
            .layout(desc.layout.raw())
            .push_next(&mut libraries);
        if let Some(extended) = flags.extended.as_mut() {
            info = info.push_next(extended);
        }
        let cache = PipelineCache::in_use(desc.cache, device)?;
        // SAFETY: the libraries hold every part once, share the layout and
        // are kept alive by the new pipeline, and the caller vouches that
        // their stages fit each other.
        let result = unsafe {
            device
                .raw()
                .create_graphics_pipelines(cache.raw(), &[info], None)
        };
        let mut traits = PipelineTraits::graphics(linked_dynamic_states(desc.libraries), flags.all);
        traits.libraries = desc
            .libraries
            .iter()
            .map(|&library| library.clone())
            .collect();
        traits.stages = desc
            .libraries
            .iter()
            .fold(vk::ShaderStageFlags::empty(), |all, library| {
                all | library.pipeline.stages()
            });
        if !traits.stages.contains(vk::ShaderStageFlags::MESH_EXT) {
            let topologies = desc
                .libraries
                .iter()
                .map(|library| library.pipeline.topology());
            traits.topology = topologies.flatten().next();
        }
        let pipeline = take_one(
            device,
            result,
            "vkCreateGraphicsPipelines",
            traits,
            desc.layout,
        )?;
        // SAFETY: the pipeline was just made on this device.
        unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
        Ok(pipeline)
    }
}

/// Checks the libraries hold every part once, share the link's layout,
/// agree on the state their parts share, and have flags that fit `flags`,
/// all of the link's.
fn check_link(desc: &LinkDesc<'_>, flags: F) -> Result<(), PipelineError> {
    let parts: Vec<Parts> = desc.libraries.iter().map(|library| library.parts).collect();
    check_link_parts(&parts)?;
    let shared = desc
        .libraries
        .iter()
        .all(|library| Arc::ptr_eq(library.pipeline.layout(), desc.layout));
    if !shared {
        return Err(PipelineError::Invalid(
            "linked libraries share the link's layout",
        ));
    }
    let states: Vec<LinkState> = desc
        .libraries
        .iter()
        .map(|library| library.shared)
        .collect();
    check_link_states(&states)?;
    check_render_passes(desc.libraries)?;
    let library_flags: Vec<F> = desc
        .libraries
        .iter()
        .map(|library| library.pipeline.flags())
        .collect();
    check_link_flags(flags, &library_flags)?;
    let by_identifier = desc.libraries.iter().map(|l| l.pipeline.by_identifier());
    check_identifier_libraries(by_identifier, flags)
}

/// Checks that `libraries` with shaders or outputs were made for compatible
/// render passes. Vertex input doesn't depend on one.
fn check_render_passes(libraries: &[&Arc<PipelineLibrary>]) -> Result<(), PipelineError> {
    let mut passes = libraries
        .iter()
        .filter(|library| library.parts != Parts::VERTEX_INPUT_INTERFACE)
        .filter_map(|library| library.render_pass.as_ref());
    let Some(first) = passes.next() else {
        return Ok(());
    };
    if passes.all(|pass| pass.is_compatible_with(first)) {
        Ok(())
    } else {
        Err(PipelineError::Invalid(
            "linked libraries are for compatible render passes",
        ))
    }
}

/// The dynamic states of all `libraries`, each once.
fn linked_dynamic_states(libraries: &[&Arc<PipelineLibrary>]) -> Vec<vk::DynamicState> {
    let mut states = Vec::new();
    for state in libraries
        .iter()
        .flat_map(|library| library.dynamic_states())
    {
        if !states.contains(state) {
            states.push(*state);
        }
    }
    states
}

fn require_library_support(device: &DeviceShared) -> Result<(), PipelineError> {
    let extension = ash::ext::graphics_pipeline_library::NAME;
    if !device.enabled_extensions().contains(&extension) {
        return Err(PipelineError::NeedsExtension(
            "VK_EXT_graphics_pipeline_library",
        ));
    }
    if !device.has(Feature::GRAPHICS_PIPELINE_LIBRARY) {
        return Err(PipelineError::FeatureNotEnabled(
            Feature::GRAPHICS_PIPELINE_LIBRARY.name(),
        ));
    }
    Ok(())
}
