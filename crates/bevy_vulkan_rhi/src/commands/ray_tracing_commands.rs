//! Recording ray traces and the dynamic ray tracing stack size.

use alloc::sync::Arc;

use ash::vk;

use super::indirect_rules::check_args;
use super::queue_rules::COMPUTE;
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::error::VulkanError;
use crate::ray_tracing::{
    check_extent, functions, ray_tracing_limits, RayTracingError, ShaderBindingTable, TraceLimits,
    INDIRECT2_SIZE,
};

/// Bytes of `VkTraceRaysIndirectCommandKHR`: a width, height and depth.
const INDIRECT_SIZE: u64 = 12;

impl CommandRecorder<'_> {
    /// Launches `extent` rays through `table`'s ray generation record.
    ///
    /// # Safety
    ///
    /// - The table's pipeline is bound, with the descriptor sets and push
    ///   constants it reads, and its stack size set if it's dynamic.
    /// - The sets hold what its shaders declare, and they stay in bounds,
    ///   as for [`Self::dispatch`].
    /// - Barriers order the structures' builds, and other accesses of what
    ///   the shaders read and write, against the trace.
    /// - Each miss, hit and callable record the shaders index lies in the
    ///   table, which still holds the handles it was made with. A ray finds
    ///   a triangle group where it meets triangles, and a procedural group
    ///   where it meets boxes.
    /// - No record's handle is zero where the pipeline's flags promise a
    ///   shader (`RAY_TRACING_NO_NULL_*`).
    /// - The pipeline has the `RAY_TRACING_OPACITY_MICROMAP_EXT` flag if its
    ///   shaders trace rays, other than by ray queries, through a structure
    ///   built with micromaps attached.
    pub unsafe fn trace_rays(
        &mut self,
        table: &Arc<ShaderBindingTable>,
        extent: [u32; 3],
    ) -> Result<(), VulkanError> {
        self.require_queue(COMPUTE)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("ray traces").into());
        }
        self.require_own_buffer(table.buffer())?;
        let device = self.device_shared();
        let fns = functions(device)?;
        let physical = device.limits();
        let limits = TraceLimits {
            group_count: physical.max_compute_work_group_count,
            group_size: physical.max_compute_work_group_size,
            max_invocations: ray_tracing_limits(device)?.max_dispatch_invocations,
        };
        check_extent(extent, &limits)?;
        let [raygen, miss, hit, callable] = table.regions()?;
        let [width, height, depth] = extent;
        // SAFETY: the extent is within the limits and the regions lie in the
        // table's buffer; the caller vouches for the bound state and the
        // ordering.
        unsafe {
            fns.cmd_trace_rays(
                self.raw(),
                &raygen,
                &miss,
                &hit,
                &callable,
                width,
                height,
                depth,
            );
        }
        self.track_buffer(table.buffer());
        self.retain(table.clone());
        Ok(())
    }

    /// Launches the rays a `VkTraceRaysIndirectCommandKHR` at `offset` in
    /// `buffer` counts, through `table`; needs
    /// `rayTracingPipelineTraceRaysIndirect`.
    ///
    /// # Safety
    ///
    /// As for [`Self::trace_rays`], with the command written, ordered
    /// before the trace as [`crate::barrier::Access::IndirectBuffer`], and
    /// within the limits `trace_rays` checks.
    pub unsafe fn trace_rays_indirect(
        &mut self,
        table: &Arc<ShaderBindingTable>,
        (buffer, offset): (&Arc<Buffer>, u64),
    ) -> Result<(), VulkanError> {
        self.require_own_buffer(table.buffer())?;
        let address = self.check_indirect_trace(
            Feature::RAY_TRACING_PIPELINE_TRACE_RAYS_INDIRECT,
            (buffer, offset),
            INDIRECT_SIZE,
        )?;
        let fns = functions(self.device_shared())?;
        let [raygen, miss, hit, callable] = table.regions()?;
        // SAFETY: the argument's place and usage were checked; the caller
        // vouches for its contents, the bound state and the ordering.
        unsafe {
            fns.cmd_trace_rays_indirect(self.raw(), &raygen, &miss, &hit, &callable, address);
        }
        self.track_buffer(table.buffer());
        self.retain(table.clone());
        self.track_buffer(buffer);
        Ok(())
    }

    /// Launches rays as the `VkTraceRaysIndirectCommand2KHR` at `offset` in
    /// `buffer` says, regions and all; needs
    /// `rayTracingPipelineTraceRaysIndirect2`.
    /// [`indirect2_arguments`](crate::ray_tracing::indirect2_arguments)
    /// writes one.
    ///
    /// # Safety
    ///
    /// As for [`Self::trace_rays_indirect`], with the command's regions
    /// lying in `table`.
    pub unsafe fn trace_rays_indirect2(
        &mut self,
        table: &Arc<ShaderBindingTable>,
        (buffer, offset): (&Arc<Buffer>, u64),
    ) -> Result<(), VulkanError> {
        self.require_own_buffer(table.buffer())?;
        let address = self.check_indirect_trace(
            Feature::RAY_TRACING_PIPELINE_TRACE_RAYS_INDIRECT2,
            (buffer, offset),
            INDIRECT2_SIZE as u64,
        )?;
        let fns = self
            .device_shared()
            .extension_fns
            .ray_tracing_maintenance1
            .as_ref()
            .ok_or(RayTracingError::NotEnabled)?;
        // SAFETY: the argument's place and usage were checked; the caller
        // vouches for its contents, the bound state and the ordering.
        unsafe { fns.cmd_trace_rays_indirect2(self.raw(), address) };
        self.track_buffer(table.buffer());
        self.retain(table.clone());
        self.track_buffer(buffer);
        Ok(())
    }

    /// Checks an indirect trace's feature and argument, returning the
    /// argument's address.
    fn check_indirect_trace(
        &self,
        feature: Feature,
        (buffer, offset): (&Buffer, u64),
        size: u64,
    ) -> Result<vk::DeviceAddress, VulkanError> {
        self.require_queue(COMPUTE)?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("ray traces").into());
        }
        functions(self.device_shared())?;
        self.require_feature(feature)?;
        self.require_usage(
            buffer,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
            "INDIRECT_BUFFER",
        )?;
        check_args(offset, size, buffer.size())?;
        Ok(buffer.device_address()? + offset)
    }

    /// Sets the stack size of a bound pipeline made with a dynamic stack
    /// size, in bytes.
    ///
    /// # Safety
    ///
    /// The size must cover what the pipeline's groups report they need, at
    /// the depth its rays recurse.
    pub unsafe fn set_ray_tracing_stack_size(&mut self, size: u32) -> Result<(), VulkanError> {
        self.require_queue(COMPUTE)?;
        let fns = functions(self.device_shared())?;
        // SAFETY: the caller vouches for the size.
        unsafe { fns.cmd_set_ray_tracing_pipeline_stack_size(self.raw(), size) };
        Ok(())
    }
}
