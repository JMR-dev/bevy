//! Errors raised while talking to Vulkan.

use ash::vk;

use crate::capabilities::resolver::ResolveError;
use crate::commands::CommandError;
use crate::descriptor::DescriptorError;
use crate::device_selection::DeviceSelectionError;
use crate::image::ImageError;
use crate::memory::MemoryError;
use crate::pipeline::{PipelineCacheError, PipelineError};
use crate::sampler::SamplerError;
use crate::staging::StagingError;

/// A failure in the Vulkan backend.
#[derive(Debug, thiserror::Error)]
pub enum VulkanError {
    /// The Vulkan loader library could not be loaded.
    #[error("could not load the Vulkan loader: {0}")]
    Loading(#[from] ash::LoadingError),
    /// A Vulkan call returned an error code.
    #[error("{call} failed: {result}")]
    Call {
        /// The Vulkan function that failed.
        call: &'static str,
        /// The error code it returned.
        result: vk::Result,
    },
    /// No physical device meets the backend's requirements.
    #[error(transparent)]
    DeviceSelection(#[from] DeviceSelectionError),
    /// The instance extensions could not be resolved.
    #[error("instance extensions: {0}")]
    InstanceExtensions(#[from] ResolveError),
    /// Recording or submitting commands failed.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// An image or view can't be created.
    #[error(transparent)]
    Image(#[from] ImageError),
    /// A descriptor layout, pool or set operation failed.
    #[error(transparent)]
    Descriptor(#[from] DescriptorError),
    /// A pipeline cache couldn't be saved or merged.
    #[error(transparent)]
    PipelineCache(#[from] PipelineCacheError),
    /// A shader module or pipeline couldn't be made.
    #[error(transparent)]
    Pipeline(#[from] PipelineError),
    /// A sampler or YCbCr conversion can't be created.
    #[error(transparent)]
    Sampler(#[from] SamplerError),
    /// Staging space couldn't be had.
    #[error(transparent)]
    Staging(#[from] StagingError),
    /// A memory allocation or host access failed.
    #[error(transparent)]
    Memory(#[from] MemoryError),
    /// A diagnostics operation was refused.
    #[error(transparent)]
    Diagnostics(#[from] crate::diagnostics::DiagnosticsError),
    /// A query operation was refused.
    #[error(transparent)]
    Query(#[from] crate::query::QueryError),
    /// A swapchain description or image operation was refused.
    #[error(transparent)]
    Swapchain(#[from] crate::swapchain::SwapchainError),
    /// A display operation was refused.
    #[error(transparent)]
    Display(#[from] crate::display::DisplayError),
    /// An external handle operation was refused.
    #[error(transparent)]
    External(#[from] crate::external::ExternalError),
    /// Device-group work was refused.
    #[error(transparent)]
    DeviceGroup(#[from] crate::device_group::DeviceGroupError),
    /// A render pass, framebuffer or subpass step was refused.
    #[error(transparent)]
    RenderPass(#[from] crate::render_pass::RenderPassError),
    /// A sparse resource or bind was refused.
    #[error(transparent)]
    Sparse(#[from] crate::sparse::SparseError),
    /// An acceleration structure, build or copy was refused.
    #[error(transparent)]
    Accel(#[from] crate::accel::AccelError),
    /// A ray tracing pipeline, table or trace was refused.
    #[error(transparent)]
    RayTracing(#[from] crate::ray_tracing::RayTracingError),
    /// A deferred operation was refused.
    #[error(transparent)]
    Deferred(#[from] crate::deferred::DeferredError),
    /// An opacity micromap, build or attachment was refused.
    #[error(transparent)]
    Micromap(#[from] crate::micromap::MicromapError),
    /// A fragment shading rate broke a rule.
    #[error(transparent)]
    ShadingRate(#[from] crate::shading_rate::ShadingRateError),
    /// A window or display handle was unavailable.
    #[error("window handle unavailable: {0}")]
    Handle(#[from] raw_window_handle::HandleError),
}

/// Attaches the name of the failing Vulkan call to a raw result.
pub trait VkResultExt<T> {
    /// Converts a Vulkan error code into a [`VulkanError::Call`] naming `call`.
    fn during(self, call: &'static str) -> Result<T, VulkanError>;
}

impl<T> VkResultExt<T> for Result<T, vk::Result> {
    fn during(self, call: &'static str) -> Result<T, VulkanError> {
        self.map_err(|result| VulkanError::Call { call, result })
    }
}
