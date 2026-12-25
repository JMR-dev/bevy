//! The pipeline object, and turning a creation call's result into one.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::flag_rules::{check_asked_flags, PipelineKind};
use super::stage::split_flags;
use super::{PipelineError, PipelineLibrary};
use crate::buffer::Buffer;
use crate::descriptor::PipelineLayout;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::ray_tracing::MadeGroup;

/// A compute, graphics or ray tracing pipeline.
#[derive(Debug)]
pub struct Pipeline {
    raw: vk::Pipeline,
    bind_point: vk::PipelineBindPoint,
    /// The states set while recording rather than at creation; empty for
    /// compute pipelines.
    dynamic_states: Vec<vk::DynamicState>,
    flags: vk::PipelineCreateFlags2KHR,
    /// The libraries it was linked from, kept alive with it.
    libraries: Vec<Arc<PipelineLibrary>>,
    /// The ray tracing libraries it links, kept alive with it.
    _linked: Vec<Arc<Pipeline>>,
    /// Its shader groups; zero unless it ray traces.
    group_count: u32,
    /// Its ray tracing groups, then each linked library's.
    ray_tracing_groups: Vec<MadeGroup>,
    /// Its graphics shader stages; empty for other pipelines.
    stages: vk::ShaderStageFlags,
    /// What it assembles primitives from, if a dynamic topology must be of the
    /// same class; `None` for other pipelines and mesh shaders.
    topology: Option<vk::PrimitiveTopology>,
    /// Whether any of its own stages was named by identifier; always false
    /// for compute pipelines, which nothing links.
    by_identifier: bool,
    /// The buffer generated compute commands bind it through, if it
    /// was made for them; kept alive with it.
    indirect_metadata: Option<Arc<Buffer>>,
    layout: Arc<PipelineLayout>,
    device: Arc<DeviceShared>,
}

impl Pipeline {
    /// The raw handle.
    pub fn raw(&self) -> vk::Pipeline {
        self.raw
    }

    /// Where the pipeline binds.
    pub fn bind_point(&self) -> vk::PipelineBindPoint {
        self.bind_point
    }

    /// The states set while recording rather than at creation.
    pub fn dynamic_states(&self) -> &[vk::DynamicState] {
        &self.dynamic_states
    }

    /// The flags it was made with, including any the RHI added.
    pub fn flags(&self) -> vk::PipelineCreateFlags2KHR {
        self.flags
    }

    /// The libraries it was linked from; empty unless it was linked.
    pub fn libraries(&self) -> &[Arc<PipelineLibrary>] {
        &self.libraries
    }

    /// The layout it was made with.
    pub fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }

    /// Its shader groups; zero unless it ray traces.
    pub fn group_count(&self) -> u32 {
        self.group_count
    }

    /// Its ray tracing groups, linked libraries' included; empty for other
    /// pipelines.
    pub(crate) fn ray_tracing_groups(&self) -> &[MadeGroup] {
        &self.ray_tracing_groups
    }

    /// Its graphics shader stages; empty for compute and ray tracing
    /// pipelines.
    pub fn stages(&self) -> vk::ShaderStageFlags {
        self.stages
    }

    /// The topology that a dynamic one must be of the class of, if any.
    pub(crate) fn topology(&self) -> Option<vk::PrimitiveTopology> {
        self.topology
    }

    /// Whether it is a library with stages named by identifier, which only
    /// pipelines that fail rather than compile may link.
    pub(super) fn by_identifier(&self) -> bool {
        self.by_identifier
    }

    /// The buffer generated compute commands bind it through; `None`
    /// unless it was made for them.
    pub fn indirect_metadata(&self) -> Option<&Arc<Buffer>> {
        self.indirect_metadata.as_ref()
    }

    /// The device it belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Refuses the pipeline for use on another device.
    pub(crate) fn require_on(&self, device: &DeviceShared) -> Result<(), PipelineError> {
        let refusal = PipelineError::Invalid("the pipeline is from another device");
        device.require_same(&self.device, refusal)
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, and command lists retain the
        // pipelines they bind until the GPU is done with them.
        unsafe { self.device.raw().destroy_pipeline(self.raw, None) };
    }
}

/// What a new pipeline is, beyond its handle and layout.
pub(super) struct PipelineTraits {
    pub bind_point: vk::PipelineBindPoint,
    pub dynamic_states: Vec<vk::DynamicState>,
    pub flags: vk::PipelineCreateFlags2KHR,
    pub libraries: Vec<Arc<PipelineLibrary>>,
    pub linked: Vec<Arc<Pipeline>>,
    pub group_count: u32,
    pub ray_tracing_groups: Vec<MadeGroup>,
    pub stages: vk::ShaderStageFlags,
    pub topology: Option<vk::PrimitiveTopology>,
    pub by_identifier: bool,
    pub indirect_metadata: Option<Arc<Buffer>>,
}

impl PipelineTraits {
    /// A compute pipeline made with `flags`.
    pub fn compute(flags: vk::PipelineCreateFlags2KHR) -> Self {
        Self {
            bind_point: vk::PipelineBindPoint::COMPUTE,
            topology: None,
            by_identifier: false,
            dynamic_states: Vec::new(),
            flags,
            libraries: Vec::new(),
            linked: Vec::new(),
            group_count: 0,
            ray_tracing_groups: Vec::new(),
            stages: vk::ShaderStageFlags::empty(),
            indirect_metadata: None,
        }
    }

    /// A ray tracing pipeline of `group_count` groups made with `flags`.
    pub fn ray_tracing(
        dynamic_states: Vec<vk::DynamicState>,
        flags: vk::PipelineCreateFlags2KHR,
        group_count: u32,
    ) -> Self {
        Self {
            bind_point: vk::PipelineBindPoint::RAY_TRACING_KHR,
            topology: None,
            by_identifier: false,
            dynamic_states,
            flags,
            libraries: Vec::new(),
            linked: Vec::new(),
            group_count,
            ray_tracing_groups: Vec::new(),
            stages: vk::ShaderStageFlags::empty(),
            indirect_metadata: None,
        }
    }

    /// A graphics pipeline or library made with `flags`, leaving
    /// `dynamic_states` to recording.
    pub fn graphics(
        dynamic_states: Vec<vk::DynamicState>,
        flags: vk::PipelineCreateFlags2KHR,
    ) -> Self {
        Self {
            bind_point: vk::PipelineBindPoint::GRAPHICS,
            topology: None,
            by_identifier: false,
            dynamic_states,
            flags,
            libraries: Vec::new(),
            linked: Vec::new(),
            group_count: 0,
            ray_tracing_groups: Vec::new(),
            stages: vk::ShaderStageFlags::empty(),
            indirect_metadata: None,
        }
    }

    /// The same, keeping `metadata` alive with the pipeline.
    pub fn with_metadata(self, metadata: Option<Arc<Buffer>>) -> Self {
        Self {
            indirect_metadata: metadata,
            ..self
        }
    }
}

/// Create flags checked against the device and split for the create info.
pub(super) struct CheckedFlags {
    pub legacy: vk::PipelineCreateFlags,
    /// The full flags, to chain when any bit is past 32.
    pub extended: Option<vk::PipelineCreateFlags2CreateInfoKHR<'static>>,
    /// The full flags.
    pub all: vk::PipelineCreateFlags2KHR,
}

/// Checks the flags a caller `asked` for on a pipeline of `kind`, joins the
/// ones the crate `added` and the descriptor buffer flag when `layout`'s
/// sets live in descriptor buffers, and splits them.
pub(super) fn check_flags(
    layout: &PipelineLayout,
    kind: PipelineKind,
    asked: vk::PipelineCreateFlags2KHR,
    added: vk::PipelineCreateFlags2KHR,
) -> Result<CheckedFlags, PipelineError> {
    let device = layout.device();
    let features = device.enabled_features();
    let mut flags = asked | added;
    let buffers = vk::PipelineCreateFlags2KHR::DESCRIPTOR_BUFFER_EXT;
    if layout.uses_descriptor_buffers() {
        flags |= buffers;
    } else if asked.contains(buffers) && !layout.set_layouts().is_empty() {
        return Err(PipelineError::Invalid(
            "DESCRIPTOR_BUFFER_EXT needs sets that live in descriptor buffers",
        ));
    }
    check_asked_flags(kind, asked & !added, |feature| features.has(feature))?;
    let (legacy, extended) = split_flags(flags, device.maintenance5().is_some())?;
    let extended =
        extended.map(|flags| vk::PipelineCreateFlags2CreateInfoKHR::default().flags(flags));
    Ok(CheckedFlags {
        legacy,
        extended,
        all: flags,
    })
}

/// The one pipeline a creation call made, or its error. On an error,
/// destroys any handles the driver made anyway, so none leak.
pub(super) fn take_one(
    device: &Arc<DeviceShared>,
    result: Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
    call: &'static str,
    traits: PipelineTraits,
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<Pipeline>, VulkanError> {
    let raw = match result {
        Ok(pipelines) => pipelines.first().copied(),
        Err((pipelines, code)) => {
            for pipeline in pipelines.into_iter().filter(|p| *p != vk::Pipeline::null()) {
                // SAFETY: the call failed, so nothing has used the handle.
                unsafe { device.raw().destroy_pipeline(pipeline, None) };
            }
            if code == vk::Result::PIPELINE_COMPILE_REQUIRED {
                return Err(PipelineError::CompileRequired.into());
            }
            return Err(code).during(call);
        }
    };
    let raw = raw
        .filter(|p| *p != vk::Pipeline::null())
        .ok_or(PipelineError::Invalid("the driver returned no pipeline"))?;
    let PipelineTraits {
        bind_point,
        dynamic_states,
        flags,
        libraries,
        linked,
        group_count,
        ray_tracing_groups,
        stages,
        topology,
        by_identifier,
        indirect_metadata,
    } = traits;
    Ok(Arc::new(Pipeline {
        raw,
        bind_point,
        dynamic_states,
        flags,
        libraries,
        _linked: linked,
        group_count,
        ray_tracing_groups,
        stages,
        topology,
        by_identifier,
        indirect_metadata,
        layout: layout.clone(),
        device: device.clone(),
    }))
}
