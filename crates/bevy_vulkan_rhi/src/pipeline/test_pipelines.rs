//! Pipelines and libraries for tests, which pair the shaders in
//! `test_shaders` with layouts and state written for them.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;

use super::{
    ComputePipelineDesc, GraphicsPipelineDesc, LinkDesc, Pipeline, PipelineLibrary,
    RayTracingLibrary, RayTracingPipelineDesc,
};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::ray_tracing::LibraryInterface;

type Made<T> = Result<Arc<T>, VulkanError>;

pub(crate) fn compute(desc: &ComputePipelineDesc<'_>) -> Made<Pipeline> {
    // SAFETY: tests write each layout for its shader.
    unsafe { Pipeline::compute(desc) }
}

pub(crate) fn compute_indirect_requirements(
    desc: &ComputePipelineDesc<'_>,
) -> Result<vk::MemoryRequirements, VulkanError> {
    // SAFETY: as for `compute`.
    unsafe { Pipeline::compute_indirect_requirements(desc) }
}

pub(crate) fn compute_indirect(
    desc: &ComputePipelineDesc<'_>,
    metadata: (&Arc<Buffer>, u64),
) -> Made<Pipeline> {
    // SAFETY: as for `compute`.
    unsafe { Pipeline::compute_indirect(desc, metadata) }
}

pub(crate) fn graphics(desc: &GraphicsPipelineDesc<'_>) -> Made<Pipeline> {
    // SAFETY: tests write each layout and state for its shaders, which are
    // written for each other.
    unsafe { Pipeline::graphics(desc) }
}

pub(crate) fn library(desc: &GraphicsPipelineDesc<'_>, parts: Parts) -> Made<PipelineLibrary> {
    // SAFETY: as for `graphics`.
    unsafe { PipelineLibrary::new(desc, parts) }
}

pub(crate) fn link(desc: &LinkDesc<'_>) -> Made<Pipeline> {
    // SAFETY: as for `graphics`.
    unsafe { Pipeline::link(desc) }
}

pub(crate) fn ray_tracing(desc: &RayTracingPipelineDesc<'_>) -> Made<Pipeline> {
    // SAFETY: as for `graphics`.
    unsafe { Pipeline::ray_tracing(desc) }
}

pub(crate) fn ray_tracing_library(
    desc: &RayTracingPipelineDesc<'_>,
    interface: LibraryInterface,
) -> Made<RayTracingLibrary> {
    // SAFETY: as for `graphics`.
    unsafe { RayTracingLibrary::new(desc, interface) }
}
