//! A one-triangle ray tracing scene for device tests: its device, input
//! buffers, structures and a compute pipeline that casts four rays down
//! the z axis with ray queries.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    build_sizes, instance, instance_bytes, AccelerationStructure, BufferSlice, BuildDesc,
    BuildMode, Geometry, Level, Triangles,
};
use crate::barrier::{Access, Shader};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CommandPool, CommandRecorder, QueueTimeline};
use crate::descriptor::BufferBinding;
use crate::descriptor::{
    BindingDesc, DescriptorAllocator, DescriptorSet, DescriptorWrite, PipelineLayout, SetBacking,
    SetLayoutCache, SetLayoutDesc,
};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::{ComputePipelineDesc, Pipeline, ShaderStage};
use crate::queue_selection::QueueRole;
use crate::test_support::{test_device_with, TestDevice};

const RAY_QUERY: &[u8] = include_bytes!("../test_shaders/ray_query.comp.spv");
const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
/// Rays 0 and 2 start over the triangle; 1 and 3 miss it.
pub(crate) const HITS: [u32; 4] = [1, 0, 1, 0];
pub(crate) const INPUT: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR.as_raw()
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS.as_raw(),
);
pub(crate) const BUILD: vk::BuildAccelerationStructureFlagsKHR =
    vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE;
/// [`BUILD`], for a structure that updates start from.
pub(crate) const UPDATABLE: vk::BuildAccelerationStructureFlagsKHR =
    vk::BuildAccelerationStructureFlagsKHR::from_raw(
        BUILD.as_raw() | vk::BuildAccelerationStructureFlagsKHR::ALLOW_UPDATE.as_raw(),
    );
/// A geometry flag that Vulkan doesn't define.
pub(crate) const UNDEFINED_FLAGS: vk::GeometryFlagsKHR = vk::GeometryFlagsKHR::from_raw(1 << 8);

/// A device with acceleration structures, ray queries and buffer addresses.
pub(crate) fn ray_device(name: &'static str) -> Option<TestDevice> {
    test_device_with(name, &ray_request())
}

/// A request for acceleration structures, ray queries and buffer
/// addresses.
pub(crate) fn ray_request() -> DeviceRequest {
    let mut request = DeviceRequest::default();
    request.extensions.extend([
        ash::khr::acceleration_structure::NAME,
        ash::khr::ray_query::NAME,
    ]);
    let features = &mut request.features;
    features.enable::<vk::PhysicalDeviceAccelerationStructureFeaturesKHR>(|f| {
        f.acceleration_structure(true)
    });
    features.enable::<vk::PhysicalDeviceRayQueryFeaturesKHR>(|f| f.ray_query(true));
    features.enable::<vk::PhysicalDeviceVulkan12Features>(|f| f.buffer_device_address(true));
    request
}

/// Orders structure writes before later builds, updates and queries; a
/// structure write covers their reads too.
pub(crate) fn order_builds(recorder: &mut CommandRecorder<'_>) {
    recorder
        .memory_barrier(
            &[Access::AccelerationStructureWrite],
            &[Access::AccelerationStructureWrite],
        )
        .unwrap();
}

/// The one instance in `buffer`, as a top level's geometry.
pub(crate) fn instance_in(buffer: &Arc<Buffer>) -> Geometry<'_> {
    Geometry::Instances {
        instances: BufferSlice::whole(buffer),
        count: 1,
        flags: vk::GeometryFlagsKHR::OPAQUE,
    }
}

/// The scene's allocator, queue and buffers.
pub(crate) struct Scene {
    pub allocator: Arc<MemoryAllocator>,
    pub timeline: Arc<QueueTimeline>,
    pub vertices: Arc<Buffer>,
    pub instances: Arc<Buffer>,
    pub scratch: Arc<Buffer>,
    pub hits: Arc<Buffer>,
}

impl Scene {
    pub(crate) fn new(test: &TestDevice) -> Self {
        Self::on(&test.device)
    }

    pub(crate) fn on(device: &Arc<DeviceShared>) -> Self {
        Self::for_role(device, QueueRole::Graphics)
    }

    /// A scene that submits to the queue serving `role`.
    pub(crate) fn for_role(device: &Arc<DeviceShared>, role: QueueRole) -> Self {
        let allocator = MemoryAllocator::new(device, AllocatorConfig::default()).unwrap();
        let timeline = QueueTimeline::new(device, role).unwrap();
        let buffer = |name, size, usage, memory| {
            let desc = BufferDesc {
                name,
                size,
                usage,
                memory,
                lifetime: Lifetime::General,
                priority: None,
            };
            Buffer::new(&allocator, &desc).unwrap()
        };
        let vertices = buffer("vertices", 36, INPUT, MemoryUsage::Upload);
        let corners = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let bytes: Vec<u8> = corners.iter().flat_map(|v| v.to_le_bytes()).collect();
        vertices.map().unwrap().write(0, &bytes).unwrap();
        let instances = buffer("instances", 64, INPUT, MemoryUsage::Upload);
        let scratch_usage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let scratch = buffer("scratch", 1 << 20, scratch_usage, MemoryUsage::DeviceLocal);
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let hits = buffer("hits", 16, storage, MemoryUsage::Readback);
        Self {
            allocator,
            timeline,
            vertices,
            instances,
            scratch,
            hits,
        }
    }

    /// The triangle, for a test to change before it is a geometry.
    pub(crate) fn triangles(&self) -> Triangles<'_> {
        Triangles {
            vertices: BufferSlice::whole(&self.vertices),
            format: vk::Format::R32G32B32_SFLOAT,
            stride: 12,
            max_vertex: 2,
            indices: None,
            transform: None,
            count: 1,
            flags: vk::GeometryFlagsKHR::OPAQUE,
            micromap: None,
        }
    }

    /// The triangle, as a bottom level's geometry.
    pub(crate) fn triangle(&self) -> Geometry<'_> {
        Geometry::Triangles(self.triangles())
    }

    /// The single instance, as a top level's geometry.
    pub(crate) fn instance_geometry(&self) -> Geometry<'_> {
        instance_in(&self.instances)
    }

    /// Writes the one instance of `bottom`, moved `x` along the x axis.
    pub(crate) fn place(&self, bottom: &AccelerationStructure, x: f32) {
        let transform = [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let flags = vk::GeometryInstanceFlagsKHR::TRIANGLE_FACING_CULL_DISABLE;
        let packed = instance(transform, (0, 0xff), (0, flags), bottom.address()).unwrap();
        let bytes = instance_bytes(&packed);
        self.instances.map().unwrap().write(0, &bytes).unwrap();
    }

    /// A bottom level of `size` bytes, which nothing is built into yet.
    pub(crate) fn bottom_level(&self, name: &str, size: u64) -> Arc<AccelerationStructure> {
        AccelerationStructure::new(&self.allocator, name, Level::Bottom, size).unwrap()
    }

    /// The end of the scratch buffer, on `alignment` but short of `needed`
    /// bytes.
    pub(crate) fn short_scratch(&self, needed: u64, alignment: u64) -> BufferSlice<'_> {
        let short = (needed - 1) / alignment * alignment;
        BufferSlice {
            buffer: &self.scratch,
            offset: self.scratch.size() - short,
        }
    }

    /// A structure of `level` sized for `geometry` built with `flags`.
    pub(crate) fn structure(
        &self,
        level: Level,
        flags: vk::BuildAccelerationStructureFlagsKHR,
        geometry: Geometry<'_>,
    ) -> Arc<AccelerationStructure> {
        let device = self.allocator.device();
        let sizes = build_sizes(device, level, flags, &[geometry]).unwrap();
        assert!(sizes.build_scratch.max(sizes.update_scratch) <= self.scratch.size());
        AccelerationStructure::new(&self.allocator, "structure", level, sizes.structure).unwrap()
    }

    /// The triangle's bottom level and a top level holding one instance of
    /// it, built and ready to trace.
    pub(crate) fn build(&self) -> (Arc<AccelerationStructure>, Arc<AccelerationStructure>) {
        self.build_with(BUILD)
    }

    /// The same, with the bottom level built with `bottom_flags`.
    pub(crate) fn build_with(
        &self,
        bottom_flags: vk::BuildAccelerationStructureFlagsKHR,
    ) -> (Arc<AccelerationStructure>, Arc<AccelerationStructure>) {
        self.build_geometry(bottom_flags, self.triangle())
    }

    /// The same, with the bottom level built from `bottom_geometry`.
    pub(crate) fn build_geometry(
        &self,
        bottom_flags: vk::BuildAccelerationStructureFlagsKHR,
        bottom_geometry: Geometry<'_>,
    ) -> (Arc<AccelerationStructure>, Arc<AccelerationStructure>) {
        let bottom = self.structure(Level::Bottom, bottom_flags, bottom_geometry);
        let top = self.structure(Level::Top, BUILD, self.instance_geometry());
        self.place(&bottom, 0.0);
        let (triangle, instances) = ([bottom_geometry], [self.instance_geometry()]);
        let scratch = BufferSlice::whole(&self.scratch);
        self.run(|recorder| {
            // SAFETY: the inputs were written before submission; the
            // barrier orders the builds, which share the scratch memory.
            unsafe {
                recorder
                    .build_acceleration_structure(&BuildDesc {
                        destination: &bottom,
                        mode: BuildMode::Build,
                        flags: bottom_flags,
                        geometries: &triangle,
                        scratch,
                        bottom_levels: &[],
                    })
                    .unwrap();
                recorder
                    .memory_barrier(
                        &[Access::AccelerationStructureWrite],
                        &[Access::AccelerationStructureWrite],
                    )
                    .unwrap();
                recorder
                    .build_acceleration_structure(&BuildDesc {
                        destination: &top,
                        mode: BuildMode::Build,
                        flags: BUILD,
                        geometries: &instances,
                        scratch,
                        bottom_levels: &[&bottom],
                    })
                    .unwrap();
            }
        });
        (bottom, top)
    }

    /// A list with what `record` records.
    pub(crate) fn list(&self, record: impl FnOnce(&mut CommandRecorder<'_>)) -> CommandList {
        let mut pool = CommandPool::new(&self.timeline, "accel").unwrap();
        let mut recorder = pool.begin().unwrap();
        record(&mut recorder);
        recorder.finish().unwrap()
    }

    /// Records with `record`, submits, and waits.
    pub(crate) fn run(&self, record: impl FnOnce(&mut CommandRecorder<'_>)) {
        let list = self.list(record);
        // SAFETY: no semaphores; the list orders its own work.
        let submission = unsafe { self.timeline.submit(vec![list], &[], &[]) }.unwrap();
        assert!(self
            .timeline
            .wait(submission, Duration::from_secs(10))
            .unwrap());
    }

    /// What each of the four rays hit.
    pub(crate) fn hits(&self) -> [u32; 4] {
        let mut bytes = [0_u8; 16];
        self.hits.map().unwrap().read(0, &mut bytes).unwrap();
        let words = bytes.as_chunks::<4>().0;
        core::array::from_fn(|index| u32::from_le_bytes(words[index]))
    }
}

/// The ray query pipeline and a set reading `top` and writing `hits`.
pub(crate) struct Tracer {
    pub pipeline: Arc<Pipeline>,
    pub layout: Arc<PipelineLayout>,
    pub set: Arc<DescriptorSet>,
    _layouts: SetLayoutCache,
    _descriptors: DescriptorAllocator,
}

impl Tracer {
    pub(crate) fn new(test: &TestDevice, scene: &Scene, top: &Arc<AccelerationStructure>) -> Self {
        Self::try_new(test, scene, top).unwrap()
    }

    /// The tracer, or why its set refused `top`.
    pub(crate) fn try_new(
        test: &TestDevice,
        scene: &Scene,
        top: &Arc<AccelerationStructure>,
    ) -> Result<Self, VulkanError> {
        Self::with_shader(test, scene, top, RAY_QUERY)
    }

    /// A tracer running the compute shader `spirv`, which reads the scene
    /// at binding 0 and writes four results at binding 1.
    pub(crate) fn with_shader(
        test: &TestDevice,
        scene: &Scene,
        top: &Arc<AccelerationStructure>,
        spirv: &[u8],
    ) -> Result<Self, VulkanError> {
        let layouts = SetLayoutCache::new(&test.device);
        let set_layout = layouts
            .get(&SetLayoutDesc {
                bindings: vec![
                    BindingDesc::new(
                        0,
                        vk::DescriptorType::ACCELERATION_STRUCTURE_KHR,
                        1,
                        COMPUTE,
                    ),
                    BindingDesc::new(1, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE),
                ],
                backing: SetBacking::Pool,
            })
            .unwrap();
        let layout = PipelineLayout::new(&test.device, "trace", &[set_layout], &[]).unwrap();
        let descriptors = DescriptorAllocator::new(&test.device);
        let set = descriptors
            .allocate(&layout.set_layouts()[0], "trace")
            .unwrap();
        let hits = [BufferBinding::whole(&scene.hits)];
        // SAFETY: the set is new, so no submission uses it.
        unsafe {
            set.write(&[
                DescriptorWrite::AccelerationStructures {
                    binding: 0,
                    first_element: 0,
                    structures: &[top],
                },
                DescriptorWrite::Buffers {
                    binding: 1,
                    first_element: 0,
                    buffers: &hits,
                },
            ])
        }?;
        let module = test_module(&test.device, "trace", spirv);
        let desc = ComputePipelineDesc::new("trace", &layout, ShaderStage::new(COMPUTE, &module));
        let pipeline = test_pipelines::compute(&desc).unwrap();
        Ok(Self {
            pipeline,
            layout,
            set,
            _layouts: layouts,
            _descriptors: descriptors,
        })
    }

    /// Traces the four rays after the top level's build, for the host.
    ///
    /// # Safety
    ///
    /// The top level's build must be recorded before this in `recorder`.
    pub(crate) unsafe fn trace(&self, recorder: &mut CommandRecorder<'_>, hits: &Arc<Buffer>) {
        recorder
            .memory_barrier(
                &[Access::AccelerationStructureWrite],
                &[Access::AccelerationStructureTrace(Shader::Compute)],
            )
            .unwrap();
        recorder.bind_pipeline(&self.pipeline).unwrap();
        recorder
            .bind_descriptor_sets(
                vk::PipelineBindPoint::COMPUTE,
                &self.layout,
                0,
                &[&self.set],
                &[],
            )
            .unwrap();
        // SAFETY: the barrier orders the build before the rays, and the
        // next one the rays' writes before the host reads.
        unsafe { recorder.dispatch(1, 1, 1) }.unwrap();
        recorder
            .buffer_barrier(
                hits,
                &[Access::ShaderStorageWrite(Shader::Compute)],
                &[Access::HostRead],
            )
            .unwrap();
    }
}
