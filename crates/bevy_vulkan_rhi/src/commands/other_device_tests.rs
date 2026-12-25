//! Device tests that command lists and queues refuse objects made on
//! another device. `device/same_device_tests.rs` covers the binds.

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::inside_rendering_tests::{dispatch_layout, flow_session, nvidia_device, nvidia_request};
use super::{CommandPool, CopyMode, Event, EventDependency, QueueTimeline, QueueTransfer};
use crate::accel::test_scene::{ray_request, Scene, Tracer, BUILD};
use crate::accel::{BufferSlice, BuildDesc, BuildMode};
use crate::barrier::{Access, Contents};
use crate::buffer::Buffer;
use crate::cuda::{CuFunction, CuModule, CudaFunction, CudaModule, KernelLaunch};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::generated_commands::GeneratedCommands;
use crate::image::{full_range, Image, ImageDesc};
use crate::memory::{MemoryBlock, MemoryUsage};
use crate::pipeline::triangle_scene::area;
use crate::query::{QueryKind, QueryPool};
use crate::queue_selection::QueueRole;
use crate::sparse::{BlockBind, PageMemory, RangeBind, SparseBinds, SparseUse};
use crate::test_fixture::{empty_framebuffer, Fixture};
use crate::test_support::{test_device, test_device_offering, test_device_with};

const GENERAL: vk::ImageLayout = vk::ImageLayout::GENERAL;
const COPY: [vk::BufferCopy; 1] = [vk::BufferCopy {
    src_offset: 0,
    dst_offset: 0,
    size: 16,
}];

/// The commands that weren't refused for another device's object.
#[derive(Default)]
struct Accepted(Vec<String>);

impl Accepted {
    /// Notes `command` unless `result` refuses its `object` for being from
    /// another device.
    fn check<T>(&mut self, command: &str, object: &str, result: Result<T, VulkanError>) {
        let said = match result {
            Ok(_) => "accepted".to_string(),
            Err(error) => error.to_string(),
        };
        if !said.ends_with(&format!("{object} is from another device")) {
            self.0.push(format!("{command}: {said}"));
        }
    }

    #[track_caller]
    fn assert_none(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

/// One of each object transfers and queries use, all made on one device.
struct Objects {
    fixture: Fixture,
    buffer: Arc<Buffer>,
    image: Arc<Image>,
    occlusion: Arc<QueryPool>,
    timestamps: Arc<QueryPool>,
    event: Arc<Event>,
}

impl Objects {
    fn on(device: &Arc<DeviceShared>) -> Self {
        let fixture = Fixture::on(device);
        let usage = vk::BufferUsageFlags::TRANSFER_SRC
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::INDIRECT_BUFFER;
        let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
        let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
        let desc = ImageDesc {
            extent: vk::Extent3D {
                width: 4,
                height: 4,
                depth: 1,
            },
            ..ImageDesc::new("copied", vk::Format::R8G8B8A8_UNORM, usage)
        };
        let image = Image::new(&fixture.allocator, &desc).unwrap();
        let pool = |kind| QueryPool::new(device, "queries", kind, 1).unwrap();
        Self {
            buffer,
            image,
            occlusion: pool(QueryKind::Occlusion),
            timestamps: pool(QueryKind::Timestamp),
            event: Event::new(device, "event", true).unwrap(),
            fixture,
        }
    }
}

fn layers() -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn buffer_commands_refuse_another_devices_buffers() {
    let Some(test) = test_device("buffer_commands_refuse_another_devices_buffers") else {
        return;
    };
    let own = Objects::on(&test.device);
    let foreign = Objects::on(&test.another_device());
    let family = own.fixture.timeline.queue().slot().family;
    let moves = |src_family, dst_family| QueueTransfer {
        src_family,
        dst_family,
        before: &[Access::TransferWrite],
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    };
    let mut pool = CommandPool::new(&own.fixture.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let mut accepted = Accepted::default();
    let theirs = &foreign.buffer;
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let copied = recorder.copy_buffer(theirs, &own.buffer, &COPY);
        accepted.check("copy_buffer from", "the buffer", copied);
        let copied = recorder.copy_buffer(&own.buffer, theirs, &COPY);
        accepted.check("copy_buffer to", "the buffer", copied);
        let filled = recorder.fill_buffer(theirs, 0, 16, 0);
        accepted.check("fill_buffer", "the buffer", filled);
        let updated = recorder.update_buffer(theirs, 0, &[0; 16]);
        accepted.check("update_buffer", "the buffer", updated);
        let dispatched = recorder.dispatch_indirect(theirs, 0);
        accepted.check("dispatch_indirect", "the buffer", dispatched);
        let released = recorder.release_buffer(theirs, &moves(family, family + 1));
        accepted.check("release_buffer", "the buffer", released);
        let acquired = recorder.acquire_buffer(theirs, &moves(family, family));
        accepted.check("acquire_buffer", "the buffer", acquired);
    }
    accepted.assert_none();
    drop(recorder.finish().unwrap());
    drop((pool, own, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn image_commands_refuse_another_devices_images() {
    let Some(test) = test_device("image_commands_refuse_another_devices_images") else {
        return;
    };
    let own = Objects::on(&test.device);
    let foreign = Objects::on(&test.another_device());
    let mut pool = CommandPool::new(&own.fixture.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let mut accepted = Accepted::default();
    let (ours, theirs) = (&own.image, &foreign.image);
    let range = full_range(theirs);
    let extent = theirs.extent();
    let texels = [vk::BufferImageCopy::default()
        .image_subresource(layers())
        .image_extent(extent)];
    let region = [vk::ImageCopy2::default()
        .src_subresource(layers())
        .dst_subresource(layers())
        .extent(extent)];
    let family = own.fixture.timeline.queue().slot().family;
    let stays = QueueTransfer {
        src_family: family,
        dst_family: family,
        before: &[Access::TransferWrite],
        after: &[Access::TransferRead],
        contents: Contents::Keep,
    };
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let write = &[Access::TransferWrite];
        let barrier = recorder.image_barrier_on(theirs, range, &[], write, Contents::Discard);
        accepted.check("image_barrier_on", "the image", barrier);
        let acquired = recorder.acquire_image(theirs, range, &stays);
        accepted.check("acquire_image", "the image", acquired);
        let leaves = QueueTransfer {
            dst_family: family + 1,
            ..stays
        };
        let released = recorder.release_image(theirs, range, &leaves);
        accepted.check("release_image", "the image", released);
        let color = vk::ClearColorValue::default();
        let cleared = recorder.clear_color_image(theirs, GENERAL, color, &[range]);
        accepted.check("clear_color_image", "the image", cleared);
        let depth = vk::ClearDepthStencilValue::default();
        let cleared = recorder.clear_depth_stencil_image(theirs, GENERAL, depth, &[range]);
        accepted.check("clear_depth_stencil_image", "the image", cleared);
        let copied = recorder.copy_image(theirs, GENERAL, ours, GENERAL, &region);
        accepted.check("copy_image from", "the image", copied);
        let copied = recorder.copy_image(ours, GENERAL, theirs, GENERAL, &region);
        accepted.check("copy_image to", "the image", copied);
        let copied = recorder.copy_buffer_to_image(&own.buffer, theirs, GENERAL, &texels);
        accepted.check("copy_buffer_to_image", "the image", copied);
        let copied = recorder.copy_buffer_to_image(&foreign.buffer, ours, GENERAL, &texels);
        accepted.check("copy_buffer_to_image", "the buffer", copied);
        let copied = recorder.copy_image_to_buffer(theirs, GENERAL, &own.buffer, &texels);
        accepted.check("copy_image_to_buffer", "the image", copied);
        let copied = recorder.copy_image_to_buffer(ours, GENERAL, &foreign.buffer, &texels);
        accepted.check("copy_image_to_buffer", "the buffer", copied);
    }
    accepted.assert_none();
    drop(recorder.finish().unwrap());
    drop((pool, own, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn query_event_and_pass_commands_refuse_another_devices_objects() {
    let name = "query_event_and_pass_commands_refuse_another_devices_objects";
    let Some(test) = test_device(name) else {
        return;
    };
    let own = Objects::on(&test.device);
    let another = test.another_device();
    let foreign = Objects::on(&another);
    let framebuffer = empty_framebuffer(&another);
    let mut pool = CommandPool::new(&own.fixture.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let mut accepted = Accepted::default();
    let theirs = &foreign.occlusion;
    let stage = vk::PipelineStageFlags2::ALL_COMMANDS;
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let reset = recorder.reset_queries(theirs, 0, 1);
        accepted.check("reset_queries", "the query pool", reset);
        let stamped = recorder.write_timestamp(&foreign.timestamps, 0, stage);
        accepted.check("write_timestamp", "the query pool", stamped);
        let copied = recorder.copy_query_results(theirs, (0, 1), (&own.buffer, 0), false);
        accepted.check("copy_query_results", "the query pool", copied);
        let to_theirs = (&foreign.buffer, 0);
        let copied = recorder.copy_query_results(&own.occlusion, (0, 1), to_theirs, false);
        accepted.check("copy_query_results", "the buffer", copied);
        let begun = recorder.begin_query(theirs, 0, false);
        accepted.check("begin_query", "the query pool", begun);
        let writes = [Access::TransferWrite];
        let dependency = EventDependency::memory(&writes, &writes).unwrap();
        let set = recorder.set_event(&foreign.event, &dependency);
        accepted.check("set_event", "the event", set);
        let begun = recorder.begin_render_pass(&framebuffer, area(), &[]);
        accepted.check("begin_render_pass", "the framebuffer", begun);
    }
    accepted.assert_none();
    drop(recorder.finish().unwrap());
    drop((pool, framebuffer, own, foreign, another));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn acceleration_structure_commands_refuse_another_devices_objects() {
    let name = "acceleration_structure_commands_refuse_another_devices_objects";
    let Some(test) = test_device_with(name, &ray_request()) else {
        return;
    };
    let another = test.another_device_with(&ray_request());
    let own = Scene::new(&test);
    let foreign = Scene::on(&another);
    let (bottom, _top) = own.build();
    let (their_bottom, their_top) = foreign.build();
    let mut accepted = Accepted::default();
    let pools = [&test.device, &another].map(|device| {
        QueryPool::new(
            device,
            "sizes",
            QueryKind::AccelerationStructureCompactedSize,
            1,
        )
    });
    let [sizes, their_sizes] = pools.map(Result::unwrap);
    let (triangle, their_triangle) = ([own.triangle()], [foreign.triangle()]);
    let scratch = BufferSlice::whole(&own.scratch);
    let their_scratch = BufferSlice::whole(&foreign.scratch);
    let build = BuildDesc {
        destination: &bottom,
        mode: BuildMode::Build,
        flags: BUILD,
        geometries: &triangle,
        scratch,
        bottom_levels: &[],
    };
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let structure = "the acceleration structure";
        let destination = recorder.build_acceleration_structure(&BuildDesc {
            destination: &their_bottom,
            ..build
        });
        accepted.check("build into", structure, destination);
        let geometry = recorder.build_acceleration_structure(&BuildDesc {
            geometries: &their_triangle,
            ..build
        });
        accepted.check("build from", "the buffer", geometry);
        let scratched = recorder.build_acceleration_structure(&BuildDesc {
            scratch: their_scratch,
            ..build
        });
        accepted.check("build through", "the buffer", scratched);
        let updated = recorder.build_acceleration_structure(&BuildDesc {
            mode: BuildMode::Update {
                source: &their_bottom,
            },
            ..build
        });
        accepted.check("update", structure, updated);
        let placed = recorder.build_acceleration_structure(&BuildDesc {
            bottom_levels: &[&their_bottom],
            ..build
        });
        accepted.check("build over", structure, placed);
        let copied = recorder.copy_acceleration_structure(&their_bottom, &bottom, CopyMode::Clone);
        accepted.check("copy from", structure, copied);
        let copied = recorder.copy_acceleration_structure(&bottom, &their_bottom, CopyMode::Clone);
        accepted.check("copy to", structure, copied);
        let sized = recorder.write_acceleration_structure_properties(&[&their_bottom], &sizes, 0);
        accepted.check("properties of", structure, sized);
        let sized = recorder.write_acceleration_structure_properties(&[&bottom], &their_sizes, 0);
        accepted.check("properties into", "the query pool", sized);
        let serialized = recorder.serialize_acceleration_structure(&their_bottom, scratch);
        accepted.check("serialize", structure, serialized);
        let serialized = recorder.serialize_acceleration_structure(&bottom, their_scratch);
        accepted.check("serialize into", "the buffer", serialized);
        let read = recorder.deserialize_acceleration_structure(their_scratch, &bottom, &[]);
        accepted.check("deserialize from", "the buffer", read);
        let read = recorder.deserialize_acceleration_structure(scratch, &their_bottom, &[]);
        accepted.check("deserialize into", structure, read);
    }
    let traced = Tracer::try_new(&test, &own, &their_top);
    accepted.check("descriptor write", "the acceleration structure", traced);
    accepted.assert_none();
    drop(recorder.finish().unwrap());
    drop((pool, sizes, their_sizes, bottom, _top, own));
    drop((their_bottom, their_top, foreign, another));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sparse_binds_refuse_another_devices_objects() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.sparse_binding(true).sparse_residency_buffer(true));
    let name = "sparse_binds_refuse_another_devices_objects";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let resident = SparseUse {
        residency: true,
        aliased: false,
    };
    let sparse = |device| {
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        Buffer::new_sparse(device, "sparse", (1, usage), resident).unwrap()
    };
    let (ours, theirs) = (sparse(&test.device), sparse(&another));
    let (own, foreign) = (Fixture::new(&test), Fixture::on(&another));
    let pages = |buffer: &Buffer, fixture: &Fixture| {
        let memory = buffer.sparse().unwrap();
        let block = memory.allocate(&fixture.allocator, "pages", 1).unwrap();
        (block, memory.page_size())
    };
    let ((block, page), (their_block, _)) = (pages(&ours, &own), pages(&theirs, &foreign));
    let mut accepted = Accepted::default();
    let cases = [
        ("bind", "the buffer", &theirs, &block),
        ("bind memory of", "the memory", &ours, &their_block),
    ];
    for (command, object, buffer, block) in cases {
        let ranges = [RangeBind::new(0, page, PageMemory { block, offset: 0 })];
        let binds = SparseBinds {
            buffers: &[(buffer, &ranges)],
            ..SparseBinds::default()
        };
        // SAFETY: nothing uses the buffers, and there are no semaphores.
        let bound = unsafe { own.timeline.bind_sparse(&binds, &[], &[]) };
        accepted.check(command, object, bound);
    }
    accepted.assert_none();
    drop((ours, block, own, theirs, their_block, foreign, another));
    test.finish();
}

/// A sparse image, and a page allocated for it.
fn sparse_image(fixture: &Fixture) -> (Arc<Image>, Arc<MemoryBlock>) {
    let usage = vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc::new("sparse", vk::Format::R8G8B8A8_UNORM, usage);
    let image = Image::new_sparse(&fixture.allocator, &desc, SparseUse::default()).unwrap();
    let memory = image.sparse().unwrap();
    let page = memory.allocate(&fixture.allocator, "page", 1).unwrap();
    (image, page)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sparse_image_binds_refuse_another_devices_objects() {
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.sparse_binding(true));
    let name = "sparse_image_binds_refuse_another_devices_objects";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let (own, foreign) = (Fixture::new(&test), Fixture::on(&another));
    let ((ours, page), (theirs, their_page)) = (sparse_image(&own), sparse_image(&foreign));
    let mut accepted = Accepted::default();
    let cases = [
        ("the image", &theirs, &page),
        ("the memory", &ours, &their_page),
    ];
    for (object, image, block) in cases {
        let memory = PageMemory { block, offset: 0 };
        let ranges = [RangeBind::new(0, block.size(), memory)];
        let blocks = [BlockBind {
            subresource: vk::ImageSubresource {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                ..Default::default()
            },
            offset: vk::Offset3D::default(),
            extent: image.extent(),
            memory: Some(memory),
        }];
        let opaque = SparseBinds {
            opaque: &[(image, &ranges)],
            ..SparseBinds::default()
        };
        let by_block = SparseBinds {
            images: &[(image, &blocks)],
            ..SparseBinds::default()
        };
        for (command, binds) in [("bind opaquely", opaque), ("bind blocks", by_block)] {
            // SAFETY: nothing uses the images, and there are no semaphores.
            let bound = unsafe { own.timeline.bind_sparse(&binds, &[], &[]) };
            accepted.check(command, object, bound);
        }
    }
    accepted.assert_none();
    drop((ours, page, own, theirs, their_page, foreign, another));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn nvidias_own_commands_refuse_another_devices_objects() {
    let name = "nvidias_own_commands_refuse_another_devices_objects";
    let Some(test) = nvidia_device(name) else {
        return;
    };
    let another = test.another_device_with(&nvidia_request());
    let (own, foreign) = (Fixture::new(&test), Fixture::on(&another));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let [ours, theirs] =
        [&own, &foreign].map(|fixture| fixture.buffer(&[0; 64], usage, MemoryUsage::Upload));
    let (layout, their_layout) = (dispatch_layout(&test.device), dispatch_layout(&another));
    let streams = [(&ours, 0)];
    let laid_out = GeneratedCommands::new(&their_layout, None, &streams, 1, &ours);
    let preprocessed = GeneratedCommands::new(&layout, None, &streams, 1, &theirs);
    let session = flow_session(&another);
    let mut ptx = include_bytes!("../test_shaders/fill.ptx").to_vec();
    ptx.push(0);
    // SAFETY: the PTX is this crate's own test kernel.
    let cuda_module = unsafe { CudaModule::new(&another, "fill", &ptx) }.unwrap();
    let cuda = CudaFunction::new(&cuda_module, c"fill").unwrap();
    // SAFETY: as above.
    let cu_module = unsafe { CuModule::new(&another, "fill", &ptx) }.unwrap();
    let cu = CuFunction::new(&cu_module, c"fill").unwrap();
    let launch = KernelLaunch {
        grid: [1; 3],
        block: [1; 3],
        shared_memory_bytes: 0,
        params: &[],
    };
    let mut pool = CommandPool::new(&own.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    let mut accepted = Accepted::default();
    // SAFETY: the list is never submitted, and refusals record nothing.
    unsafe {
        let executed = recorder.execute_generated_commands(&laid_out, false);
        accepted.check("execute", "the generated commands' layout", executed);
        let executed = recorder.execute_generated_commands(&preprocessed, false);
        accepted.check("execute through", "the buffer", executed);
        let expanded = recorder.decompress_memory_indirect_count(&theirs, 0, &ours, 0, 1);
        accepted.check("decompress", "the buffer", expanded);
        let launched = recorder.launch_cuda_kernel(&cuda, &launch);
        accepted.check("launch_cuda_kernel", "the function", launched);
        let launched = recorder.launch_cu_kernel(&cu, &launch);
        accepted.check("launch_cu_kernel", "the function", launched);
    }
    drop(recorder.finish().unwrap());
    let timeline = QueueTimeline::new(&test.device, QueueRole::OpticalFlow).unwrap();
    let mut flow_pool = CommandPool::new(&timeline, "flow refusal").unwrap();
    let mut recorder = flow_pool.begin().unwrap();
    // SAFETY: as above.
    let executed = unsafe { recorder.optical_flow_execute(&session, &[]) };
    accepted.check("optical_flow_execute", "the session", executed);
    accepted.assert_none();
    drop(recorder.finish().unwrap());
    drop((pool, flow_pool, timeline, layout, ours, own));
    drop((cu, cuda, session, their_layout, theirs, foreign, another));
    test.finish();
}
