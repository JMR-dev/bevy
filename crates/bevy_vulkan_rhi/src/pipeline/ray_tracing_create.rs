//! Making a ray tracing pipeline or library: checking its description,
//! then building the create info, with libraries, an interface and
//! replayed handles when given.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::flag_rules::PipelineKind;
use super::library_parts::{stage_flags, ALL_PARTS};
use super::object::{check_flags, take_one, PipelineTraits};
use super::ray_tracing_library::require_pipeline_library;
use super::stage::{any_by_identifier, check_identifier_libraries, RawStages, StageSupport};
use super::{Pipeline, PipelineCache, PipelineError, RayTracingPipelineDesc};
use crate::deferred::ClaimedOperation;
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::ray_tracing::{
    check_groups, check_library_flags, check_linking, check_promised_hits, check_recursion,
    check_replay_handles, functions, ray_tracing_limits, LibraryInterface, LinkedLibrary, Linking,
    MadeGroup, RayTracingError,
};

type CreateResult = Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>;

/// Makes the pipeline `desc` describes, as a library when
/// `building_library`.
///
/// # Safety
///
/// As for [`Pipeline::ray_tracing`].
pub(super) unsafe fn create_ray_tracing(
    desc: &RayTracingPipelineDesc<'_>,
    building_library: bool,
) -> Result<Arc<Pipeline>, VulkanError> {
    let device = desc.layout.device();
    let fns = functions(device)?;
    let group_count = check_desc(device, desc, building_library)?;
    // Libraries share the layout, so their stages were checked before.
    desc.layout
        .require_resources_for(stage_flags(desc.stages, ALL_PARTS), 0)?;
    let library_flag = if building_library {
        F::LIBRARY
    } else {
        F::empty()
    };
    let mut flags = check_flags(
        desc.layout,
        PipelineKind::RayTracing,
        desc.flags,
        library_flag,
    )?;
    let linked_flags = desc.libraries.iter().map(|l| l.pipeline().flags());
    check_library_flags(flags.all, linked_flags)?;
    let by_identifier = desc.libraries.iter().map(|l| l.pipeline().by_identifier());
    check_identifier_libraries(by_identifier, flags.all)?;
    let mut raw_stages = RawStages::new(desc.stages, &StageSupport::of(device, flags.all))?;
    let stage_infos = raw_stages.infos();
    let groups = raw_groups(desc, ray_tracing_limits(device)?.replay_handle_size);
    let dynamic_states = if desc.dynamic_stack_size {
        vec![vk::DynamicState::RAY_TRACING_PIPELINE_STACK_SIZE_KHR]
    } else {
        Vec::new()
    };
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let libraries: Vec<_> = desc.libraries.iter().map(|l| l.pipeline().raw()).collect();
    let library_info = vk::PipelineLibraryCreateInfoKHR::default().libraries(&libraries);
    let interface = desc.interface.map(raw_interface);
    let mut info = vk::RayTracingPipelineCreateInfoKHR::default()
        .flags(flags.legacy)
        .stages(&stage_infos)
        .groups(&groups)
        .max_pipeline_ray_recursion_depth(desc.max_recursion_depth)
        .layout(desc.layout.raw());
    if desc.dynamic_stack_size {
        info = info.dynamic_state(&dynamic);
    }
    if !libraries.is_empty() {
        info = info.library_info(&library_info);
    }
    if let Some(interface) = interface.as_ref() {
        info = info.library_interface(interface);
    }
    if let Some(extended) = flags.extended.as_mut() {
        info = info.push_next(extended);
    }
    let cache = PipelineCache::in_use(desc.cache, device)?;
    let deferral = claim_deferral(desc)?;
    // SAFETY: the description was checked, the layout, modules and
    // libraries belong to this device, and the caller vouches for the
    // stages.
    let result = unsafe { call_create(fns, info, cache.raw(), deferral) };
    let mut traits = PipelineTraits::ray_tracing(dynamic_states.clone(), flags.all, group_count);
    traits.linked = desc
        .libraries
        .iter()
        .map(|l| l.pipeline().clone())
        .collect();
    traits.ray_tracing_groups = all_groups(desc);
    traits.by_identifier = any_by_identifier(desc.stages);
    let call = "vkCreateRayTracingPipelinesKHR";
    let pipeline = take_one(device, result, call, traits, desc.layout)?;
    // SAFETY: the pipeline was just made on this device.
    unsafe { device.set_object_name(pipeline.raw(), desc.name) }?;
    Ok(pipeline)
}

/// Claims the operation `desc` defers to, if any, with the threads to join
/// it on.
fn claim_deferral<'a>(
    desc: &RayTracingPipelineDesc<'a>,
) -> Result<Option<(ClaimedOperation<'a>, usize)>, PipelineError> {
    let Some(deferral) = desc.deferred else {
        return Ok(None);
    };
    let refusal = PipelineError::Invalid("the deferred operation is from another device");
    desc.layout
        .device()
        .require_same(deferral.operation.device(), refusal)?;
    let claimed = deferral
        .operation
        .claim()
        .ok_or(PipelineError::Invalid("the deferred operation is in use"))?;
    Ok(Some((claimed, deferral.threads)))
}

/// Runs the creation call, joining any deferred work before returning.
///
/// # Safety
///
/// `info` must be valid for the device `fns` was loaded for.
unsafe fn call_create(
    fns: &ash::khr::ray_tracing_pipeline::Device,
    info: vk::RayTracingPipelineCreateInfoKHR<'_>,
    cache: vk::PipelineCache,
    deferral: Option<(ClaimedOperation<'_>, usize)>,
) -> CreateResult {
    let operation = deferral
        .as_ref()
        .map_or(vk::DeferredOperationKHR::null(), |(operation, _)| {
            operation.raw()
        });
    // Deferred work may read the array until `complete` returns, so it can't
    // be a temporary of the call.
    let infos = [info];
    // SAFETY: the infos and everything they point to outlive the call and
    // any deferred work, which `complete` finishes before returning; the
    // caller vouches for the info, and no other command uses the claimed
    // operation.
    let result = unsafe { fns.create_ray_tracing_pipelines(operation, cache, &infos, None) };
    match deferral {
        Some((operation, threads)) => operation.complete(result, threads),
        None => result,
    }
}

/// Checks `desc` and returns the pipeline's groups, its libraries'
/// included.
fn check_desc(
    device: &DeviceShared,
    desc: &RayTracingPipelineDesc<'_>,
    building_library: bool,
) -> Result<u32, VulkanError> {
    let limits = ray_tracing_limits(device)?;
    if building_library || !desc.libraries.is_empty() || desc.interface.is_some() {
        require_pipeline_library(device)?;
    }
    if desc
        .libraries
        .iter()
        .any(|library| !Arc::ptr_eq(library.pipeline().layout(), desc.layout))
    {
        return Err(PipelineError::Invalid("libraries share the linking pipeline's layout").into());
    }
    check_stages(desc, building_library)?;
    if desc.deferred.is_some() && desc.flags.contains(F::EARLY_RETURN_ON_FAILURE) {
        return Err(
            PipelineError::Invalid("a deferred pipeline can't return early on failure").into(),
        );
    }
    check_recursion(desc.max_recursion_depth, limits.max_recursion_depth)?;
    let linked: Vec<LinkedLibrary> = desc.libraries.iter().map(|l| l.linked()).collect();
    let own_groups = u32::try_from(desc.groups.len())
        .map_err(|_| RayTracingError::Invalid("too many groups"))?;
    let linking = Linking {
        own_groups,
        building_library,
        max_recursion_depth: desc.max_recursion_depth,
        interface: desc.interface,
        libraries: &linked,
    };
    let group_count = check_linking(&linking, limits.max_hit_attribute_size)?;
    if let Some(handles) = desc.replay_handles {
        if !desc
            .flags
            .contains(F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY)
        {
            return Err(
                RayTracingError::Invalid("replaying handles needs the capture flag").into(),
            );
        }
        check_replay_handles(handles.len(), desc.groups.len(), limits.replay_handle_size)?;
    }
    Ok(group_count)
}

/// Checks `desc` has stages, of its own or its libraries', and groups that
/// fit them.
fn check_stages(
    desc: &RayTracingPipelineDesc<'_>,
    building_library: bool,
) -> Result<(), RayTracingError> {
    if desc.stages.is_empty() && desc.libraries.is_empty() {
        return Err(RayTracingError::Invalid(
            "a ray tracing pipeline has stages or links libraries",
        ));
    }
    let stages: Vec<_> = desc.stages.iter().map(|stage| stage.stage).collect();
    let raygen_elsewhere =
        building_library || desc.libraries.iter().any(|library| library.has_raygen());
    check_groups(&stages, desc.groups, raygen_elsewhere)?;
    check_promised_hits(desc.groups, desc.flags)
}

/// The groups of `desc`, then each of its libraries', as Vulkan numbers them.
fn all_groups(desc: &RayTracingPipelineDesc<'_>) -> Vec<MadeGroup> {
    let stages: Vec<_> = desc.stages.iter().map(|stage| stage.stage).collect();
    let mut groups = MadeGroup::all(desc.groups, &stages);
    for library in desc.libraries {
        groups.extend_from_slice(library.pipeline().ray_tracing_groups());
    }
    groups
}

/// The groups' create infos, each pointing at its replayed handle if any.
fn raw_groups(
    desc: &RayTracingPipelineDesc<'_>,
    replay_handle_size: u32,
) -> Vec<vk::RayTracingShaderGroupCreateInfoKHR<'static>> {
    let groups = desc.groups.iter().map(|group| group.raw());
    match desc.replay_handles {
        // `check_desc` made sure there's one nonzero-sized handle a group.
        Some(handles) => groups
            .zip(handles.chunks_exact(replay_handle_size as usize))
            .map(|(raw, handle)| raw.shader_group_capture_replay_handle(handle.as_ptr().cast()))
            .collect(),
        None => groups.collect(),
    }
}

fn raw_interface(
    interface: LibraryInterface,
) -> vk::RayTracingPipelineInterfaceCreateInfoKHR<'static> {
    vk::RayTracingPipelineInterfaceCreateInfoKHR::default()
        .max_pipeline_ray_payload_size(interface.max_payload_size)
        .max_pipeline_ray_hit_attribute_size(interface.max_hit_attribute_size)
}
