//! Recording command buffers, submitting them on a queue's timeline, and
//! keeping their resources alive until the GPU is done with them.

#[expect(
    unsafe_code,
    reason = "records acceleration structure builds and copies"
)]
mod accel_commands;
#[expect(unsafe_code, reason = "records acceleration structure serialization")]
mod accel_serial_commands;
mod active_scope;
#[cfg(test)]
mod active_scope_tests;
#[expect(unsafe_code, reason = "records barriers")]
mod barrier_commands;
mod barrier_rules;
#[cfg(test)]
mod barrier_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records barriers where some are refused")]
mod barrier_tests;
mod clear_rules;
#[cfg(test)]
mod clear_rules_tests;
#[expect(
    unsafe_code,
    reason = "creates, reads and waits on a timeline semaphore"
)]
mod completion;
#[expect(unsafe_code, reason = "records conditional rendering")]
mod conditional;
#[expect(unsafe_code, reason = "records memory decompression")]
mod decompress_commands;
#[cfg(test)]
#[expect(unsafe_code, reason = "records decompressions")]
mod decompress_device_tests;
mod decompress_rules;
#[cfg(test)]
mod decompress_rules_tests;
#[expect(unsafe_code, reason = "binds descriptor heaps and set offsets")]
mod descriptor_buffer_commands;
#[expect(
    unsafe_code,
    reason = "records push constants and descriptor set binds"
)]
mod descriptor_commands;
#[cfg(test)]
#[expect(unsafe_code, reason = "writes sets and submits lists that use them")]
mod descriptor_commands_tests;
#[expect(unsafe_code, reason = "records device masks and dispatch bases")]
mod device_group_commands;
#[expect(unsafe_code, reason = "binds vertex buffers and records draws")]
mod draw;
#[expect(unsafe_code, reason = "records draws whose arguments the GPU reads")]
mod draw_indirect;
#[expect(unsafe_code, reason = "records several draws in one call")]
mod draw_multi;
#[expect(unsafe_code, reason = "sets Vulkan 1.3's dynamic state")]
mod dynamic_1_3;
#[expect(unsafe_code, reason = "sets line stipple and depth bias")]
mod dynamic_bias_stipple;
#[expect(unsafe_code, reason = "sets Vulkan 1.0's dynamic state")]
mod dynamic_core;
#[expect(unsafe_code, reason = "sets rasterization and multisample state")]
mod dynamic_eds3;
#[expect(unsafe_code, reason = "sets blend state per attachment")]
mod dynamic_eds3_blend;
#[expect(unsafe_code, reason = "sets conservative rasterization and coverage")]
mod dynamic_eds3_coverage;
#[cfg(test)]
mod dynamic_eds3_tests;
#[expect(unsafe_code, reason = "sets dynamic state from extensions")]
mod dynamic_ext;
#[expect(unsafe_code, reason = "sets sample and attachment locations")]
mod dynamic_locations;
mod dynamic_support;
#[cfg(test)]
mod dynamic_support_tests;
mod dynamic_tracker;
#[cfg(test)]
mod dynamic_tracker_tests;
#[expect(unsafe_code, reason = "sets vendors' dynamic state")]
mod dynamic_vendor;
#[cfg(test)]
mod dynamic_vendor_tests;
#[expect(unsafe_code, reason = "creates events and records their commands")]
mod event;
#[cfg(test)]
#[expect(unsafe_code, reason = "records work split by events")]
mod event_tests;
mod feedback_rules;
#[cfg(test)]
mod feedback_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits work held back by a semaphore")]
pub(crate) mod gate;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits work behind the gate")]
mod gate_tests;
#[expect(unsafe_code, reason = "records NVIDIA's generated commands")]
mod generated_commands;
#[expect(unsafe_code, reason = "records barriers and copies on images")]
mod image_commands;
#[expect(
    unsafe_code,
    reason = "records image clears, copies, blits and resolves"
)]
mod image_transfer;
#[cfg(test)]
#[expect(unsafe_code, reason = "records transfers that are refused")]
mod image_transfer_refusal_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits image transfers")]
mod image_transfer_tests;
#[expect(unsafe_code, reason = "binds index buffers")]
mod index;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits lists that bind index buffers")]
mod index_tests;
mod indirect_rules;
#[cfg(test)]
mod indirect_rules_tests;
mod inheritance_rules;
#[cfg(test)]
mod inheritance_rules_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
pub(crate) mod inside_rendering_tests;
#[expect(unsafe_code, reason = "records CUDA kernel launches")]
mod kernel_commands;
#[expect(unsafe_code, reason = "labels command lists and queues")]
mod labels;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits labeled lists")]
mod labels_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands inside rendering")]
mod local_read_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits work on buffers the host maps")]
mod mapping_tests;
#[expect(unsafe_code, reason = "records buffer markers and checkpoints")]
mod marker_commands;
#[expect(unsafe_code, reason = "records mesh draws")]
mod mesh_draw;
mod mesh_rules;
#[cfg(test)]
mod mesh_rules_tests;
#[expect(unsafe_code, reason = "records micromap builds and copies")]
mod micromap_commands;
#[expect(unsafe_code, reason = "records micromap serialization")]
mod micromap_serial_commands;
#[cfg(test)]
#[expect(unsafe_code, reason = "records queries in multiview rendering")]
mod multiview_query_tests;
#[expect(unsafe_code, reason = "records indirect memory copies")]
mod nv_copy_commands;
#[cfg(test)]
#[expect(unsafe_code, reason = "records indirect copies and image barriers")]
mod nv_copy_device_tests;
mod nv_copy_rules;
#[cfg(test)]
mod nv_copy_rules_tests;
#[expect(unsafe_code, reason = "records NVIDIA's shading rate commands")]
mod nv_shading_rate_commands;
#[expect(unsafe_code, reason = "records optical flow runs")]
mod optical_flow_commands;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod other_device_extension_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod other_device_tests;
mod own_objects;
#[expect(unsafe_code, reason = "records queue ownership transfers")]
mod ownership;
#[cfg(test)]
#[expect(unsafe_code, reason = "moves resources between queue families")]
mod ownership_tests;
#[expect(unsafe_code, reason = "binds pipelines and records dispatches")]
mod pipeline_commands;
#[expect(unsafe_code, reason = "records saving a pipeline's metadata")]
mod pipeline_metadata;
#[expect(unsafe_code, reason = "creates, resets and destroys command pools")]
mod pool;
#[expect(unsafe_code, reason = "records push descriptors")]
mod push_descriptors;
#[expect(unsafe_code, reason = "records query resets, scopes and copies")]
mod query_commands;
mod queue_rules;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that queues refuse")]
mod queue_rules_tests;
#[expect(unsafe_code, reason = "records ray traces")]
mod ray_tracing_commands;
#[expect(unsafe_code, reason = "records copies and dynamic rendering")]
mod recorder;
#[expect(unsafe_code, reason = "records render passes")]
mod render_pass_commands;
#[expect(unsafe_code, reason = "records and executes secondary lists")]
mod secondary;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and executes secondary lists")]
mod secondary_state_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and executes secondary lists")]
mod secondary_tests;
#[expect(unsafe_code, reason = "binds shader objects")]
mod shader_object_commands;
#[expect(unsafe_code, reason = "sets the fragment shading rate")]
mod shading_rate_commands;
mod stage_rules;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands whose stages are refused")]
mod stage_rules_tests;
mod structure_writes;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits lists")]
mod tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records transfers that are never submitted")]
mod tiling_feature_tests;
#[expect(unsafe_code, reason = "submits command lists to a queue")]
mod timeline;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits lists to the wrong queue")]
mod timeline_ownership_tests;
mod transfer_rules;
#[cfg(test)]
#[expect(unsafe_code, reason = "records transfers that are refused")]
pub(crate) mod transfer_tests;
#[expect(unsafe_code, reason = "records transform feedback")]
mod transform_feedback;
#[expect(unsafe_code, reason = "records video coding scopes")]
mod video_coding;
#[expect(unsafe_code, reason = "records video decoding")]
mod video_decode;
#[expect(unsafe_code, reason = "records video encoding")]
mod video_encode;
mod viewport;
#[cfg(test)]
mod viewport_tests;

pub use self::accel_commands::CopyMode;
pub(crate) use self::completion::Completion;
pub use self::dynamic_1_3::StencilOps;
pub use self::dynamic_bias_stipple::DepthBias2;
pub(crate) use self::dynamic_bias_stipple::LineStippleFns;
pub use self::dynamic_locations::{InputAttachmentIndices, SampleLocations};
pub use self::event::{Event, EventDependency};
pub use self::index::{rendering_area_granularity, IndexType};
pub use self::indirect_rules::IndirectDraws;
pub use self::ownership::QueueTransfer;
pub use self::pool::CommandPool;
pub use self::recorder::{CommandList, CommandRecorder};
pub use self::secondary::SecondaryUsage;
pub(crate) use self::stage_rules::missing_stage_feature;
pub use self::timeline::{QueueTimeline, Submission};
pub use self::transform_feedback::{FeedbackBuffer, FeedbackCounter};
pub(crate) use self::viewport::rect_fits;
use ash::vk;

use crate::barrier::BarrierError;
use crate::queue_selection::QueueRole;

/// Recording and submission failures that aren't a failed Vulkan call.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// The device has no queue for the role; the request didn't ask for it.
    #[error("the device has no {0:?} queue")]
    NoQueueForRole(QueueRole),
    /// Another `QueueTimeline` already submits to this queue.
    #[error("another timeline already owns this queue")]
    TimelineTaken,
    /// Command lists from the pool are still recorded or in flight.
    #[error("command lists from this pool are still in use")]
    PoolBusy,
    /// A list or submission belongs to another timeline.
    #[error("the command list or submission belongs to another queue timeline")]
    WrongTimeline,
    /// A buffer or image lacks the usage a command needs.
    #[error("the resource was not created with {0}")]
    MissingUsage(&'static str),
    /// An image's format lacks a feature a command needs.
    #[error("{format:?} lacks {feature} with the image's tiling")]
    MissingFormatFeature {
        /// The image's format.
        format: vk::Format,
        /// The missing feature.
        feature: &'static str,
    },
    /// The call needs a device extension, and its feature, that isn't enabled.
    #[error("this needs {0} enabled")]
    NeedsExtension(&'static str),
    /// A release or acquire was recorded on the wrong queue family.
    #[error("releases record on the source family and acquires on the destination")]
    WrongQueueFamily,
    /// The list's queue family has none of the capabilities a command needs.
    #[error("this records on a queue family with one of {0:?}")]
    WrongQueue(vk::QueueFlags),
    /// A secondary list was submitted or began a render pass, or a primary
    /// list was executed.
    #[error("only primary lists are submitted and begin render passes, and only secondary lists are executed")]
    WrongLevel,
    /// A secondary list was executed in the wrong rendering context, or a
    /// list drew in rendering that takes its draws from secondary lists.
    #[error("{0}")]
    SecondaryContext(&'static str),
    /// The host can't read or change a device-only event.
    #[error("device-only events can't be used from the host")]
    DeviceOnlyEvent,
    /// A label was ended with none open.
    #[error("no debug label is open")]
    NoOpenLabel,
    /// A list was finished with labels still open.
    #[error("{0} debug labels are still open")]
    LabelsOpen(u32),
    /// An image's sample count doesn't suit the command.
    #[error("wrong sample count: {0}")]
    SampleCount(&'static str),
    /// A command reaches past the end of a buffer.
    #[error("bytes {offset}..{offset}+{size} are outside a {buffer_size}-byte buffer")]
    OutOfRange {
        /// Start of the range.
        offset: u64,
        /// Length of the range.
        size: u64,
        /// Size of the buffer.
        buffer_size: u64,
    },
    /// An offset or size breaks an alignment rule.
    #[error("misaligned: {0}")]
    Misaligned(&'static str),
    /// The call breaks a Vulkan rule.
    #[error("{0}")]
    Invalid(&'static str),
    /// Work that doesn't nest, such as transform feedback, is already
    /// active.
    #[error("{0} is already active")]
    AlreadyActive(&'static str),
    /// Work being ended isn't active.
    #[error("{0} isn't active")]
    NotActive(&'static str),
    /// Work is ending outside the rendering scope it began in.
    #[error("{0} ends in the rendering scope it began in")]
    WrongScope(&'static str),
    /// A list is ending with work still active.
    #[error("{0} is still active")]
    StillActive(&'static str),
    /// The call needs a device feature that isn't enabled.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// A command was recorded outside dynamic rendering, where it must be.
    #[error("{0} are recorded inside dynamic rendering")]
    OutsideRendering(&'static str),
    /// A draw needs dynamic state the bound pipeline declares but the list
    /// hasn't set.
    #[error("the bound pipeline's dynamic state {0:?} isn't set")]
    DynamicStateUnset(vk::DynamicState),
    /// State was set after binding a pipeline that makes it static.
    #[error("{0:?} was set, but the bound pipeline makes it static")]
    DynamicStateStatic(vk::DynamicState),
    /// A command was recorded inside dynamic rendering, where it isn't allowed.
    #[error("{0} are recorded outside dynamic rendering")]
    InsideRendering(&'static str),
    /// A count is over a device limit.
    #[error("{value} is over {what} ({max})")]
    OverLimit {
        /// The limit.
        what: &'static str,
        /// The value asked for.
        value: u32,
        /// The device's limit.
        max: u32,
    },
    /// The accesses don't form a barrier.
    #[error(transparent)]
    Barrier(#[from] BarrierError),
}
