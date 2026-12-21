//! Ray tracing pipelines, and the group handles and stack sizes drivers
//! report for them.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::object::{check_flags, take_one, PipelineTraits};
use super::stage::{RawStages, StageSupport};
use super::{Pipeline, PipelineCache, PipelineError, ShaderStage};
use crate::deferred::DeferredOperation;
use crate::descriptor::PipelineLayout;
use crate::error::{VkResultExt, VulkanError};
use crate::ray_tracing::{
    check_groups, check_recursion, functions, ray_tracing_limits, RayTracingError, ShaderGroup,
};

/// What a ray tracing pipeline is made from.
#[derive(Clone, Copy, Debug)]
pub struct RayTracingPipelineDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The layout.
    pub layout: &'a Arc<PipelineLayout>,
    /// The stages, which groups name by index.
    pub stages: &'a [ShaderStage<'a>],
    /// The groups, which shader binding tables name by index.
    pub groups: &'a [ShaderGroup],
    /// How deep rays may recurse; 1 lets only ray generation trace.
    pub max_recursion_depth: u32,
    /// Whether the stack size is set while recording.
    pub dynamic_stack_size: bool,
    /// A cache to look in and add to.
    pub cache: Option<&'a PipelineCache>,
    /// Create flags.
    pub flags: vk::PipelineCreateFlags2KHR,
    /// A deferred operation to compile on, if any.
    pub deferred: Option<Deferral<'a>>,
}

/// A deferred operation a pipeline compiles on, joined on up to `threads`
/// threads, the calling one included, before creation returns.
#[derive(Clone, Copy, Debug)]
pub struct Deferral<'a> {
    /// The operation, which must not be in use.
    pub operation: &'a DeferredOperation,
    /// The most threads to join on.
    pub threads: usize,
}

impl Pipeline {
    /// A ray tracing pipeline. Libraries aren't supported yet.
    pub fn ray_tracing(desc: &RayTracingPipelineDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        let device = desc.layout.device();
        let fns = functions(device)?;
        let limits = ray_tracing_limits(device)?;
        if desc.flags.contains(vk::PipelineCreateFlags2KHR::LIBRARY) {
            return Err(
                PipelineError::Invalid("ray tracing libraries aren't supported yet").into(),
            );
        }
        let stage_flags: Vec<_> = desc.stages.iter().map(|stage| stage.stage).collect();
        check_groups(&stage_flags, desc.groups, false)?;
        check_recursion(desc.max_recursion_depth, limits.max_recursion_depth)?;
        let mut flags = check_flags(device, desc.layout, desc.flags)?;
        let mut raw_stages = RawStages::new(desc.stages, &StageSupport::of(device, flags.all))?;
        let stage_infos = raw_stages.infos();
        let groups: Vec<_> = desc.groups.iter().map(|group| group.raw()).collect();
        let dynamic_states = if desc.dynamic_stack_size {
            vec![vk::DynamicState::RAY_TRACING_PIPELINE_STACK_SIZE_KHR]
        } else {
            Vec::new()
        };
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let mut info = vk::RayTracingPipelineCreateInfoKHR::default()
            .flags(flags.legacy)
            .stages(&stage_infos)
            .groups(&groups)
            .max_pipeline_ray_recursion_depth(desc.max_recursion_depth)
            .layout(desc.layout.raw());
        if desc.dynamic_stack_size {
            info = info.dynamic_state(&dynamic);
        }
        if let Some(extended) = flags.extended.as_mut() {
            info = info.push_next(extended);
        }
        let cache = desc
            .cache
            .map_or(vk::PipelineCache::null(), PipelineCache::raw);
        let operation = desc
            .deferred
            .map_or(vk::DeferredOperationKHR::null(), |deferred| {
                deferred.operation.raw()
            });
        // SAFETY: the infos and everything they point to outlive the call
        // and any deferred work, which `complete` finishes before they
        // drop; the groups were checked against the stages, and the layout
        // and modules belong to this device.
        let result = unsafe { fns.create_ray_tracing_pipelines(operation, cache, &[info], None) };
        let result = match desc.deferred {
            Some(deferred) => deferred.operation.complete(result, deferred.threads),
            None => result,
        };
        let group_count = u32::try_from(groups.len()).unwrap_or(u32::MAX);
        let traits = PipelineTraits::ray_tracing(dynamic_states.clone(), flags.all, group_count);
        let pipeline = take_one(
            device,
            result,
            "vkCreateRayTracingPipelinesKHR",
            traits,
            desc.layout,
        )?;
        // SAFETY: the pipeline was just made on this device.
        unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
        Ok(pipeline)
    }

    /// The handles of `count` groups from `first`, in group order, for a
    /// shader binding table.
    pub fn group_handles(&self, first: u32, count: u32) -> Result<Vec<u8>, VulkanError> {
        self.check_groups(first, count)?;
        let fns = functions(self.device())?;
        let handle_size = ray_tracing_limits(self.device())?.sbt.handle_size as usize;
        let size = handle_size * count as usize;
        // SAFETY: the groups are the pipeline's own, and the data is sized
        // for their handles.
        unsafe { fns.get_ray_tracing_shader_group_handles(self.raw(), first, count, size) }
            .during("vkGetRayTracingShaderGroupHandlesKHR")
    }

    /// The stack bytes `shader` of `group` needs, for working out a
    /// dynamic stack size.
    pub fn group_stack_size(
        &self,
        group: u32,
        shader: vk::ShaderGroupShaderKHR,
    ) -> Result<u64, VulkanError> {
        self.check_groups(group, 1)?;
        let fns = functions(self.device())?;
        // SAFETY: the group is the pipeline's own.
        Ok(unsafe { fns.get_ray_tracing_shader_group_stack_size(self.raw(), group, shader) })
    }

    fn check_groups(&self, first: u32, count: u32) -> Result<(), RayTracingError> {
        if self.bind_point() != vk::PipelineBindPoint::RAY_TRACING_KHR {
            return Err(RayTracingError::Invalid(
                "only ray tracing pipelines have groups",
            ));
        }
        match first.checked_add(count) {
            Some(end) if count > 0 && end <= self.group_count() => Ok(()),
            _ => Err(RayTracingError::Invalid(
                "the groups run past the pipeline's",
            )),
        }
    }
}
