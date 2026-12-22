//! Checks for mesh draws: the stages bound, and group counts within the
//! device's limits. No Vulkan calls.

use ash::vk;

use super::CommandError;

type Stage = vk::ShaderStageFlags;

/// The size of `VkDrawMeshTasksIndirectCommandEXT`.
pub(crate) const DRAW_MESH_TASKS: u32 = 12;

/// The limits on one mesh draw's groups, and their names for errors.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MeshGroupLimits {
    counts: [u32; 3],
    total: u32,
    count_name: &'static str,
    total_name: &'static str,
}

impl MeshGroupLimits {
    /// The task shader's limits when one is bound, else the mesh shader's:
    /// a draw's groups run the first of the two.
    pub fn new(properties: &vk::PhysicalDeviceMeshShaderPropertiesEXT<'_>, task: bool) -> Self {
        if task {
            Self {
                counts: properties.max_task_work_group_count,
                total: properties.max_task_work_group_total_count,
                count_name: "maxTaskWorkGroupCount",
                total_name: "maxTaskWorkGroupTotalCount",
            }
        } else {
            Self {
                counts: properties.max_mesh_work_group_count,
                total: properties.max_mesh_work_group_total_count,
                count_name: "maxMeshWorkGroupCount",
                total_name: "maxMeshWorkGroupTotalCount",
            }
        }
    }
}

/// Checks each of a draw's group counts, and their product, is within
/// `limits`.
pub(crate) fn check_mesh_groups(
    groups: [u32; 3],
    limits: &MeshGroupLimits,
) -> Result<(), CommandError> {
    for (value, max) in groups.into_iter().zip(limits.counts) {
        if value > max {
            return Err(CommandError::OverLimit {
                what: limits.count_name,
                value,
                max,
            });
        }
    }
    let total = groups
        .into_iter()
        .map(u64::from)
        .fold(1, u64::saturating_mul);
    if total > u64::from(limits.total) {
        return Err(CommandError::OverLimit {
            what: limits.total_name,
            value: u32::try_from(total).unwrap_or(u32::MAX),
            max: limits.total,
        });
    }
    Ok(())
}

/// Checks the stages a mesh draw would run hold a mesh shader and no
/// vertex shader, and says whether a task shader runs first.
pub(crate) fn mesh_draw_stages(stages: Stage) -> Result<bool, CommandError> {
    if !stages.contains(Stage::MESH_EXT) || stages.contains(Stage::VERTEX) {
        return Err(CommandError::Invalid(
            "mesh draws need a mesh shader and no vertex shader",
        ));
    }
    Ok(stages.contains(Stage::TASK_EXT))
}

/// Checks the stages a vertex draw would run hold no mesh shader.
pub(crate) fn check_vertex_draw_stages(stages: Stage) -> Result<(), CommandError> {
    if stages.contains(Stage::MESH_EXT) {
        return Err(CommandError::Invalid(
            "vertex draws need a pipeline without mesh shaders",
        ));
    }
    Ok(())
}
