//! Ray tracing pipeline libraries (`VK_KHR_pipeline_library`): shader
//! groups compiled ahead, then linked into pipelines that trace.

use alloc::sync::Arc;

use ash::vk;

use super::ray_tracing_create::create_ray_tracing;
use super::{Pipeline, PipelineError, RayTracingPipelineDesc};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::ray_tracing::{LibraryInterface, LinkedLibrary};

/// Shader groups of a ray tracing pipeline, to link into others. It can't
/// be bound or traced, only linked, so its pipeline stays private:
///
/// ```compile_fail,E0624
/// # fn pipeline_of(library: &bevy_vulkan_rhi::pipeline::RayTracingLibrary) {
/// library.pipeline();
/// # }
/// ```
#[derive(Debug)]
pub struct RayTracingLibrary {
    pipeline: Arc<Pipeline>,
    interface: LibraryInterface,
    max_recursion_depth: u32,
    has_raygen: bool,
}

impl RayTracingLibrary {
    /// A library of `desc`'s groups, made with its recursion depth and
    /// `interface`, which every pipeline linking it shares.
    ///
    /// # Safety
    ///
    /// As for [`Pipeline::ray_tracing`].
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::pipeline::{RayTracingLibrary, RayTracingPipelineDesc};
    /// # use bevy_vulkan_rhi::ray_tracing::LibraryInterface;
    /// # fn make(desc: &RayTracingPipelineDesc<'_>, interface: LibraryInterface) {
    /// RayTracingLibrary::new(desc, interface);
    /// # }
    /// ```
    pub unsafe fn new(
        desc: &RayTracingPipelineDesc<'_>,
        interface: LibraryInterface,
    ) -> Result<Arc<Self>, VulkanError> {
        require_pipeline_library(desc.layout.device())?;
        let desc = &RayTracingPipelineDesc {
            interface: Some(interface),
            ..*desc
        };
        // SAFETY: the caller vouches for the stages.
        let pipeline = unsafe { create_ray_tracing(desc, true) }?;
        let own_raygen = desc
            .stages
            .iter()
            .any(|stage| stage.stage == vk::ShaderStageFlags::RAYGEN_KHR);
        Ok(Arc::new(Self {
            pipeline,
            interface,
            max_recursion_depth: desc.max_recursion_depth,
            has_raygen: own_raygen || desc.libraries.iter().any(|library| library.has_raygen()),
        }))
    }

    /// The library's pipeline, made with `LIBRARY`.
    pub(crate) fn pipeline(&self) -> &Arc<Pipeline> {
        &self.pipeline
    }

    /// Whether one of its stages, or of the libraries it links, generates
    /// rays.
    pub fn has_raygen(&self) -> bool {
        self.has_raygen
    }

    /// What linking checks of it.
    pub fn linked(&self) -> LinkedLibrary {
        LinkedLibrary {
            group_count: self.pipeline.group_count(),
            max_recursion_depth: self.max_recursion_depth,
            interface: self.interface,
        }
    }
}

/// Checks the device can make and link ray tracing libraries.
pub(super) fn require_pipeline_library(device: &DeviceShared) -> Result<(), PipelineError> {
    if device
        .enabled_extensions()
        .contains(&ash::khr::pipeline_library::NAME)
    {
        Ok(())
    } else {
        Err(PipelineError::NeedsExtension("VK_KHR_pipeline_library"))
    }
}
