//! Mesh draws: groups of task or mesh shaders, counted on the host or
//! read from buffers.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::IndirectDraws;
use super::mesh_rules::{check_mesh_groups, mesh_draw_stages, MeshGroupLimits, DRAW_MESH_TASKS};
use super::queue_rules::GRAPHICS;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::device::extension_properties;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Draws `groups` workgroups of the bound task shader, or of the mesh
    /// shader when no task shader is bound. Counts over the device's
    /// limits are refused before recording.
    ///
    /// # Safety
    ///
    /// A graphics pipeline with a mesh shader, or shader objects with one,
    /// made for the current rendering's formats is bound, with every
    /// descriptor set, push constant and dynamic state it reads. The sets
    /// hold what its shaders declare, and they stay in bounds, as for
    /// [`Self::dispatch`]. Its sample count fits the attachments, as for
    /// [`Self::draw`].
    pub unsafe fn draw_mesh_tasks(&mut self, groups: [u32; 3]) -> Result<(), VulkanError> {
        let (fns, limits) = self.mesh_draws()?;
        check_mesh_groups(groups, &limits)?;
        let [x, y, z] = groups;
        // SAFETY: inside rendering with a mesh shader bound and the counts
        // within limits; the caller vouches for the bound state.
        unsafe { fns.cmd_draw_mesh_tasks(self.raw(), x, y, z) };
        Ok(())
    }

    /// Draws `draws.count` times with `VkDrawMeshTasksIndirectCommandEXT`s
    /// read from `buffer`. Several draws need `multiDrawIndirect`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_mesh_tasks`], with the commands written, within
    /// the device's group limits, and ordered before the draw as
    /// [`crate::barrier::Access::IndirectBuffer`].
    pub unsafe fn draw_mesh_tasks_indirect(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
    ) -> Result<(), VulkanError> {
        let (fns, _) = self.mesh_draws()?;
        self.check_indirect_args(buffer, draws, DRAW_MESH_TASKS)?;
        // SAFETY: inside rendering with a mesh shader bound, and the
        // arguments' layout checked; the caller vouches for their contents.
        unsafe {
            fns.cmd_draw_mesh_tasks_indirect(
                self.raw(),
                buffer.raw(),
                draws.offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        Ok(())
    }

    /// Draws up to `draws.count` times, as many as the `u32` at the count
    /// buffer's offset says, with commands read from `buffer`. Needs
    /// `drawIndirectCount`.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_mesh_tasks_indirect`], with the count written
    /// and ordered the same way.
    pub unsafe fn draw_mesh_tasks_indirect_count(
        &mut self,
        buffer: &Arc<Buffer>,
        draws: IndirectDraws,
        (count_buffer, count_offset): (&Arc<Buffer>, u64),
    ) -> Result<(), VulkanError> {
        let (fns, _) = self.mesh_draws()?;
        self.check_counted_args(buffer, draws, (count_buffer, count_offset), DRAW_MESH_TASKS)?;
        // SAFETY: as for `draw_mesh_tasks_indirect`, with the count's
        // place checked.
        unsafe {
            fns.cmd_draw_mesh_tasks_indirect_count(
                self.raw(),
                buffer.raw(),
                draws.offset,
                count_buffer.raw(),
                count_offset,
                draws.count,
                draws.stride,
            );
        }
        self.track_buffer(buffer);
        self.track_buffer(count_buffer);
        Ok(())
    }

    /// The extension's functions and the group limits of the stages bound,
    /// once a mesh draw is known to be allowed here.
    fn mesh_draws(&self) -> Result<(ash::ext::mesh_shader::Device, MeshGroupLimits), CommandError> {
        let missing = || CommandError::NeedsExtension("VK_EXT_mesh_shader");
        let device = self.device_shared();
        let fns = device
            .extension_fns
            .mesh_shader
            .clone()
            .ok_or_else(missing)?;
        let task = self.require_mesh_rendering()?;
        let properties = extension_properties::<vk::PhysicalDeviceMeshShaderPropertiesEXT>(
            device,
            ash::ext::mesh_shader::NAME,
        )
        .ok_or_else(missing)?;
        Ok((fns, MeshGroupLimits::new(&properties, task)))
    }

    /// Checks a mesh draw is inside rendering with a mesh shader bound and
    /// every dynamic state it needs, and says whether a task shader runs
    /// first.
    pub(super) fn require_mesh_rendering(&self) -> Result<bool, CommandError> {
        self.require_queue(GRAPHICS)?;
        if self.rendering.is_none() {
            return Err(CommandError::OutsideRendering("draws"));
        }
        let task = mesh_draw_stages(self.drawn_stages()?)?;
        self.dynamic.check_draw()?;
        Ok(task)
    }
}
