//! Which queue families may record which commands. Vulkan names the queues
//! each command takes; any one of them is enough.

use ash::vk;
use ash::vk::QueryPipelineStatisticFlags as Statistics;
use ash::vk::QueueFlags as Queues;
use ash::vk::ShaderStageFlags as Stages;

use super::{CommandError, CommandRecorder};
use crate::query::QueryKind;

/// Draws, their state, and rendering.
pub(super) const GRAPHICS: Queues = Queues::GRAPHICS;
/// Dispatches, ray traces and acceleration structure work.
pub(super) const COMPUTE: Queues = Queues::COMPUTE;
/// What shaders of any kind share, such as push constants.
pub(super) const SHADERS: Queues = Queues::from_raw(GRAPHICS.as_raw() | COMPUTE.as_raw());
/// Copies.
pub(super) const TRANSFERS: Queues = Queues::from_raw(SHADERS.as_raw() | Queues::TRANSFER.as_raw());
/// Queries and events.
pub(super) const QUERIES: Queues = Queues::from_raw(
    SHADERS.as_raw() | Queues::VIDEO_DECODE_KHR.as_raw() | Queues::VIDEO_ENCODE_KHR.as_raw(),
);
/// Barriers and timestamps.
pub(super) const BARRIERS: Queues = Queues::from_raw(TRANSFERS.as_raw() | QUERIES.as_raw());
/// Optical flow.
pub(super) const OPTICAL_FLOW: Queues = Queues::OPTICAL_FLOW_NV;
/// Debug labels.
pub(super) const LABELS: Queues = Queues::from_raw(BARRIERS.as_raw() | OPTICAL_FLOW.as_raw());

/// The stages only a graphics queue runs; the rest run on compute queues.
const GRAPHICS_STAGES: Stages = Stages::from_raw(
    Stages::ALL_GRAPHICS.as_raw() | Stages::TASK_EXT.as_raw() | Stages::MESH_EXT.as_raw(),
);

impl CommandRecorder<'_> {
    /// Whether the list's queue family has one of `any_of`.
    pub(super) fn records_on(&self, any_of: Queues) -> bool {
        self.queue_flags().intersects(any_of)
    }

    /// Checks the list's queue family has one of `any_of`.
    pub(super) fn require_queue(&self, any_of: Queues) -> Result<(), CommandError> {
        if self.records_on(any_of) {
            Ok(())
        } else {
            Err(CommandError::WrongQueue(any_of))
        }
    }

    /// Checks the list's queue family runs pipelines of `bind_point`.
    pub(super) fn require_bind_point(
        &self,
        bind_point: vk::PipelineBindPoint,
    ) -> Result<(), CommandError> {
        self.require_queue(bind_point_queue(bind_point))
    }

    /// Checks the list's queue family runs every one of `stages`.
    pub(super) fn require_stages(&self, stages: Stages) -> Result<(), CommandError> {
        self.require_each(stage_queues(stages))
    }

    /// Checks the list's queue family can begin queries of `kind`.
    pub(super) fn require_query_queue(&self, kind: QueryKind) -> Result<(), CommandError> {
        self.require_each(query_queues(kind))
    }

    fn require_each(&self, needed: [Option<Queues>; 2]) -> Result<(), CommandError> {
        needed
            .into_iter()
            .flatten()
            .try_for_each(|queue| self.require_queue(queue))
    }
}

/// The queue that runs pipelines of `bind_point`: ray tracing runs on
/// compute queues.
pub(super) fn bind_point_queue(bind_point: vk::PipelineBindPoint) -> Queues {
    if bind_point == vk::PipelineBindPoint::GRAPHICS {
        GRAPHICS
    } else {
        COMPUTE
    }
}

/// The queues that `stages` need, all of them.
pub(super) fn stage_queues(stages: Stages) -> [Option<Queues>; 2] {
    [
        stages.intersects(GRAPHICS_STAGES).then_some(GRAPHICS),
        stages.intersects(!GRAPHICS_STAGES).then_some(COMPUTE),
    ]
}

/// The queues that queries of `kind` need, all of them.
pub(super) fn query_queues(kind: QueryKind) -> [Option<Queues>; 2] {
    let compute = Statistics::COMPUTE_SHADER_INVOCATIONS;
    match kind {
        QueryKind::PipelineStatistics(flags) => [
            flags.intersects(!compute).then_some(GRAPHICS),
            flags.intersects(compute).then_some(COMPUTE),
        ],
        QueryKind::Occlusion | QueryKind::MeshPrimitivesGenerated => [Some(GRAPHICS), None],
        _ => [Some(QUERIES), None],
    }
}
