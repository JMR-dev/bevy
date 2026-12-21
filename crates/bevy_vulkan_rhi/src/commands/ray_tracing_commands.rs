//! Recording ray traces and the dynamic ray tracing stack size.

use alloc::sync::Arc;

use super::{CommandError, CommandRecorder};
use crate::error::VulkanError;
use crate::ray_tracing::{
    check_extent, functions, ray_tracing_limits, ShaderBindingTable, TraceLimits,
};

impl CommandRecorder<'_> {
    /// Launches `extent` rays through `table`'s ray generation record.
    ///
    /// # Safety
    ///
    /// - The table's pipeline is bound, with the descriptor sets and push
    ///   constants it reads, and its stack size set if it's dynamic.
    /// - Barriers order the structures' builds, and other accesses of what
    ///   the shaders read and write, against the trace.
    pub unsafe fn trace_rays(
        &mut self,
        table: &Arc<ShaderBindingTable>,
        extent: [u32; 3],
    ) -> Result<(), VulkanError> {
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("ray traces").into());
        }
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
        self.retain(table.clone());
        Ok(())
    }

    /// Sets the stack size of a bound pipeline made with a dynamic stack
    /// size, in bytes.
    ///
    /// # Safety
    ///
    /// The size must cover what the pipeline's groups report they need, at
    /// the depth its rays recurse.
    pub unsafe fn set_ray_tracing_stack_size(&mut self, size: u32) -> Result<(), VulkanError> {
        let fns = functions(self.device_shared())?;
        // SAFETY: the caller vouches for the size.
        unsafe { fns.cmd_set_ray_tracing_pipeline_stack_size(self.raw(), size) };
        Ok(())
    }
}
