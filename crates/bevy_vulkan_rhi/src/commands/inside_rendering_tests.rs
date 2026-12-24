//! Device tests that commands Vulkan keeps outside rendering are refused
//! inside it. Each row records one command, which refuses with a name for
//! its kind. Most are given arguments a later check would refuse too, so a
//! row passes only when rendering is what refused it.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::OpticalFlowGridSizeFlagsNV as Grid;

use super::{CommandError, CommandPool, CommandRecorder, CopyMode, QueueTimeline, QueueTransfer};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::{BufferSlice, BuildDesc, BuildMode, Level};
use crate::barrier::{Access, Contents};
use crate::cuda::{CuFunction, CuModule, CudaFunction, CudaModule, KernelLaunch};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::generated_commands::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::memory::MemoryUsage;
use crate::optical_flow::{OpticalFlowSession, OpticalFlowSessionDesc, OpticalFlowSupport};
use crate::pipeline::compute_tests::{scale_layout, COMPUTE, SCALE};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{area, submit_and_wait};
use crate::pipeline::{ComputePipelineDesc, ShaderStage};
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::ray_tracing::test_pipeline::{
    bindings, desc, modules, ray_tracing_request, stages, table,
};
use crate::ray_tracing::ShaderBindingTable;
use crate::test_fixture::{empty_framebuffer, Fixture};
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

type Record<'a> = Box<dyn FnOnce(&mut CommandRecorder<'_>) -> Result<(), VulkanError> + 'a>;

/// A command, the kind its refusal names, and what records it.
pub(crate) struct Row<'a> {
    command: &'static str,
    kind: &'static str,
    record: Record<'a>,
}

pub(crate) fn row<'a>(
    command: &'static str,
    kind: &'static str,
    record: impl FnOnce(&mut CommandRecorder<'_>) -> Result<(), VulkanError> + 'a,
) -> Row<'a> {
    Row {
        command,
        kind,
        record: Box::new(record),
    }
}

/// Begins rendering on `timeline`'s queue and asserts each row's command is
/// refused for being inside it.
pub(crate) fn assert_refused_inside_rendering(timeline: &Arc<QueueTimeline>, rows: Vec<Row<'_>>) {
    let mut pool = CommandPool::new(timeline, "inside rendering").unwrap();
    let mut recorder = pool.begin().unwrap();
    let info = vk::RenderingInfo::default()
        .render_area(area())
        .layer_count(1);
    // SAFETY: the rendering has no attachments.
    unsafe { recorder.begin_rendering(&info) }.unwrap();
    for Row {
        command,
        kind,
        record,
    } in rows
    {
        let refused = record(&mut recorder);
        assert!(
            matches!(
                refused,
                Err(VulkanError::Command(CommandError::InsideRendering(named))) if named == kind
            ),
            "{command}: expected a refusal of {kind}, got {refused:?}"
        );
    }
    // SAFETY: the rendering began above, and nothing was recorded in it.
    unsafe { recorder.end_rendering() };
    submit_and_wait(timeline, recorder.finish().unwrap());
}

/// A move of a resource between the queue's family and another.
fn moves(src_family: u32, dst_family: u32) -> QueueTransfer<'static> {
    QueueTransfer {
        src_family,
        dst_family,
        before: &[Access::TransferWrite],
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rendering_refuses_dispatches_copies_transfers_and_passes() {
    let Some(test) = test_device("rendering_refuses_dispatches_copies_transfers_and_passes") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let buffer = fixture.buffer(&[0; 16], usage, MemoryUsage::Upload);
    let pool = QueryPool::new(&test.device, "occlusion", QueryKind::Occlusion, 1).unwrap();
    let framebuffer = empty_framebuffer(&test.device);
    let family = fixture.timeline.queue().slot().family;
    let (away, back) = (moves(family, family + 1), moves(family + 1, family));
    // SAFETY: every command is refused before it records.
    let rows = unsafe {
        vec![
            row("dispatch_base", "dispatches", |recorder| {
                recorder.dispatch_base([0; 3], [u32::MAX; 3])
            }),
            row("dispatch_indirect", "dispatches", |recorder| {
                recorder.dispatch_indirect(&buffer, 0)
            }),
            row("copy_query_results", "query result copies", |recorder| {
                recorder.copy_query_results(&pool, (0, 2), (&buffer, 0), false)
            }),
            row("release_buffer", "ownership transfers", |recorder| {
                recorder.release_buffer(&buffer, &away)
            }),
            row("acquire_buffer", "ownership transfers", |recorder| {
                recorder.acquire_buffer(&buffer, &back)
            }),
            row("begin_rendering", "renderings", |recorder| {
                recorder.begin_rendering(&vk::RenderingInfo::default())
            }),
            row("begin_render_pass", "render passes", |recorder| {
                recorder.begin_render_pass(&framebuffer, area(), &[])
            }),
        ]
    };
    assert_refused_inside_rendering(&fixture.timeline, rows);
    drop((framebuffer, pool, buffer, fixture));
    test.finish();
}

/// Traces through `table`, each with arguments past a limit or in a buffer
/// without the usage they need.
fn trace_rows<'a>(table: &'a Arc<ShaderBindingTable>, scene: &'a Scene) -> Vec<Row<'a>> {
    // SAFETY: every command is refused before it records.
    unsafe {
        vec![
            row("trace_rays", "ray traces", |recorder| {
                recorder.trace_rays(table, [u32::MAX; 3])
            }),
            row("trace_rays_indirect", "ray traces", |recorder| {
                recorder.trace_rays_indirect(table, (&scene.scratch, 0))
            }),
        ]
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rendering_refuses_ray_tracing_commands() {
    let name = "rendering_refuses_ray_tracing_commands";
    let Some(test) = test_device_with(name, &ray_tracing_request()) else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let set = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let pipeline = test_pipelines::ray_tracing(&desc(&set.layout, &stages(&modules))).unwrap();
    let table = table(&scene, &pipeline);
    let kind = QueryKind::AccelerationStructureCompactedSize;
    let pool = QueryPool::new(&test.device, "sizes", kind, 1).unwrap();
    let misaligned = BufferSlice {
        buffer: &scene.scratch,
        offset: 1,
    };
    let triangle = [scene.triangle()];
    let build = BuildDesc {
        destination: &bottom,
        mode: BuildMode::Build,
        flags: BUILD,
        geometries: &triangle,
        scratch: misaligned,
        bottom_levels: &[],
    };
    let kind = "acceleration structure commands";
    // SAFETY: every command is refused before it records.
    let structure_rows = unsafe {
        vec![
            row("build_acceleration_structure", kind, |recorder| {
                recorder.build_acceleration_structure(&build)
            }),
            row("copy_acceleration_structure", kind, |recorder| {
                recorder.copy_acceleration_structure(&bottom, &top, CopyMode::Clone)
            }),
            row(
                "write_acceleration_structure_properties",
                kind,
                |recorder| recorder.write_acceleration_structure_properties(&[], &pool, 0),
            ),
            row("serialize_acceleration_structure", kind, |recorder| {
                recorder.serialize_acceleration_structure(&bottom, misaligned)
            }),
            row("deserialize_acceleration_structure", kind, |recorder| {
                recorder.deserialize_acceleration_structure(misaligned, &bottom, &[])
            }),
        ]
    };
    let mut rows = trace_rows(&table, &scene);
    rows.extend(structure_rows);
    assert_refused_inside_rendering(&scene.timeline, rows);
    drop((pool, table, pipeline, modules, set, top, bottom, scene));
    test.finish();
}

const NVIDIA_EXTENSIONS: [&core::ffi::CStr; 6] = [
    ash::nv::device_generated_commands::NAME,
    ash::nv::device_generated_commands_compute::NAME,
    ash::nv::memory_decompression::NAME,
    ash::nv::cuda_kernel_launch::NAME,
    ash::nvx::binary_import::NAME,
    ash::nv::optical_flow::NAME,
];

/// A device with NVIDIA's own commands, or `None` without them.
pub(super) fn nvidia_device(name: &'static str) -> Option<TestDevice> {
    let needed = [
        "deviceGeneratedCommands",
        "deviceGeneratedCompute",
        "deviceGeneratedComputePipelines",
        "memoryDecompression",
        "cudaKernelLaunchFeatures",
        "opticalFlow",
    ];
    support_for(name, &NVIDIA_EXTENSIONS, &needed)?;
    test_device_with(name, &nvidia_request())
}

/// A request for NVIDIA's own commands.
pub(super) fn nvidia_request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.extend(NVIDIA_EXTENSIONS);
    request.queue_roles.push(QueueRole::OpticalFlow);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(
        |f: vk::PhysicalDeviceDeviceGeneratedCommandsComputeFeaturesNV| {
            f.device_generated_compute(true)
                .device_generated_compute_pipelines(true)
        },
    );
    features
        .enable(|f: vk::PhysicalDeviceMemoryDecompressionFeaturesNV| f.memory_decompression(true));
    features.enable(|f: vk::PhysicalDeviceCudaKernelLaunchFeaturesNV| {
        f.cuda_kernel_launch_features(true)
    });
    features.enable(|f: vk::PhysicalDeviceOpticalFlowFeaturesNV| f.optical_flow(true));
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    request
}

/// A layout of one generated dispatch.
pub(super) fn dispatch_layout(device: &Arc<DeviceShared>) -> Arc<IndirectCommandsLayout> {
    let tokens = [Token {
        kind: TokenKind::Dispatch,
        stream: 0,
        offset: 0,
    }];
    let desc = IndirectCommandsLayoutDesc {
        name: "generated dispatch",
        bind_point: vk::PipelineBindPoint::COMPUTE,
        usage: vk::IndirectCommandsLayoutUsageFlagsNV::empty(),
        tokens: &tokens,
        strides: &[12],
    };
    IndirectCommandsLayout::new(device, &desc).unwrap()
}

/// An optical flow session over the smallest frames the device takes.
pub(super) fn flow_session(device: &Arc<DeviceShared>) -> Arc<OpticalFlowSession> {
    let support = OpticalFlowSupport::of_device(device).unwrap();
    let [width, height] = support.min_size;
    let grid = Grid::from_raw(1 << support.output_grids.as_raw().trailing_zeros());
    let format = vk::Format::R8_UNORM;
    let desc = OpticalFlowSessionDesc::new("flow", width, height, format, grid);
    OpticalFlowSession::new(device, &desc).unwrap()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rendering_refuses_nvidias_own_commands() {
    let Some(test) = nvidia_device("rendering_refuses_nvidias_own_commands") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (_layouts, layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let desc = ComputePipelineDesc::new("scale", &layout, ShaderStage::new(COMPUTE, &module));
    let pipeline = test_pipelines::compute(&desc).unwrap();
    let buffer = fixture.buffer(&[0; 64], vk::BufferUsageFlags::empty(), MemoryUsage::Upload);
    let generated = dispatch_layout(&test.device);
    let commands = GeneratedCommands::new(&generated, None, &[], 1, &buffer);
    let session = flow_session(&test.device);
    let mut ptx = include_bytes!("../test_shaders/fill.ptx").to_vec();
    ptx.push(0);
    // SAFETY: the PTX is this crate's own test kernel.
    let cuda_module = unsafe { CudaModule::new(&test.device, "fill", &ptx) }.unwrap();
    let cuda = CudaFunction::new(&cuda_module, c"fill").unwrap();
    // SAFETY: as above.
    let cu_module = unsafe { CuModule::new(&test.device, "fill", &ptx) }.unwrap();
    let cu = CuFunction::new(&cu_module, c"fill").unwrap();
    let launch = KernelLaunch {
        grid: [0; 3],
        block: [1; 3],
        shared_memory_bytes: 0,
        params: &[],
    };
    // SAFETY: every command is refused before it records.
    let rows = unsafe {
        vec![
            row(
                "preprocess_generated_commands",
                "preprocessing generated commands",
                |recorder| recorder.preprocess_generated_commands(&commands),
            ),
            row(
                "execute_generated_commands",
                "generated dispatches",
                |recorder| recorder.execute_generated_commands(&commands, false),
            ),
            row(
                "update_pipeline_indirect_buffer",
                "pipeline metadata updates",
                |recorder| recorder.update_pipeline_indirect_buffer(&pipeline),
            ),
            row("decompress_memory", "decompressions", |recorder| {
                recorder.decompress_memory(&[])
            }),
            row(
                "decompress_memory_indirect_count",
                "decompressions",
                |recorder| recorder.decompress_memory_indirect_count(&buffer, 0, &buffer, 0, 0),
            ),
            row("launch_cuda_kernel", "kernel launches", |recorder| {
                recorder.launch_cuda_kernel(&cuda, &launch)
            }),
            row("launch_cu_kernel", "kernel launches", |recorder| {
                recorder.launch_cu_kernel(&cu, &launch)
            }),
            row(
                "optical_flow_execute",
                "optical flow executions",
                |recorder| recorder.optical_flow_execute(&session, &[]),
            ),
        ]
    };
    assert_refused_inside_rendering(&fixture.timeline, rows);
    drop((cu, cuda, session, generated, buffer, pipeline));
    drop((module, layout, fixture));
    test.finish();
}
