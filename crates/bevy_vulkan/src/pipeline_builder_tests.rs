//! Device tests for pipelines built from Bevy descriptors: a compute
//! pipeline dispatched and read back, and render pipelines built and refused.
//!
//! Ignored by default because CI machines have no GPU. Run them with
//! `cargo test -p bevy_vulkan -- --ignored`.

use alloc::borrow::Cow;
use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;
use bevy_asset::uuid::Uuid;
use bevy_asset::Handle;
use bevy_material::descriptor::{
    BindGroupLayoutDescriptor, ComputePipelineDescriptor, FragmentState, RenderPipelineDescriptor,
    VertexState,
};
use bevy_mesh::VertexBufferLayout;
use bevy_shader::Shader;
use bevy_vulkan_rhi::barrier::{Access, Shader as ShaderStage};
use bevy_vulkan_rhi::buffer::{Buffer, BufferDesc};
use bevy_vulkan_rhi::commands::{CommandPool, QueueTimeline};
use bevy_vulkan_rhi::descriptor::{BufferBinding, DescriptorAllocator, DescriptorWrite};
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::device_request::DeviceRequest;
use bevy_vulkan_rhi::image::format::format_features;
use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};
use bevy_vulkan_rhi::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use bevy_vulkan_rhi::pipeline::Pipeline;
use bevy_vulkan_rhi::queue_selection::QueueRole;
use bevy_vulkan_rhi::validation::{ValidationExtras, VALIDATION_EXTRA_ENV};
use wgpu_types as wgt;

use crate::adapter::texture_format;
use crate::entry_point::EntryPointError;
use crate::pipeline_builder::{BuildError, PipelineBuilder};
use crate::shader::VulkanShaderCache;

const VALUES: u32 = 256;

const SCALE_WGSL: &str = r"
    var<immediate> multiplier: u32;
    @group(0) @binding(0) var<storage, read> source: array<u32>;
    @group(0) @binding(1) var<storage, read_write> destination: array<u32>;

    @compute @workgroup_size(64)
    fn scale(@builtin(global_invocation_id) id: vec3<u32>) {
        destination[id.x] = source[id.x] * multiplier + 1u;
    }
";

const MESH_WGSL: &str = r"
    @vertex
    fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
        return vec4<f32>(position, 1.0);
    }

    @fragment
    fn fragment() -> @location(0) vec4<f32> {
        return vec4<f32>(0.0, 1.0, 0.0, 1.0);
    }
";

/// A device with its instance and shader tooling, torn down in order.
struct Setup {
    shaders: VulkanShaderCache,
    builder: PipelineBuilder,
    device: Arc<DeviceShared>,
    instance: Arc<InstanceShared>,
}

impl Setup {
    fn new() -> Self {
        Self::with(&DeviceRequest::default())
    }

    fn with(request: &DeviceRequest) -> Self {
        let extras = std::env::var(VALIDATION_EXTRA_ENV).unwrap_or_default();
        let options = InstanceOptions {
            validation_extras: ValidationExtras::parse(&extras).expect(VALIDATION_EXTRA_ENV),
            ..InstanceOptions::default()
        };
        let instance = InstanceShared::new(options).expect("instance");
        assert!(
            instance.validation_enabled(),
            "the validation layer is missing"
        );
        let device = DeviceShared::new(&instance, request, None).expect("device");
        Self {
            shaders: VulkanShaderCache::new(&device),
            builder: PipelineBuilder::new(&device),
            device,
            instance,
        }
    }

    /// Adds `source` to the shader cache under a fresh handle.
    fn shader(&mut self, source: &'static str, n: u128) -> Handle<Shader> {
        let handle = Handle::<Shader>::Uuid(Uuid::from_u128(n), Default::default());
        self.shaders
            .set_shader(handle.id(), Shader::from_wgsl(source, "test.wgsl"));
        handle
    }

    /// Drops everything, then checks the validation layer saw no errors.
    fn finish(self) {
        let log = self.instance.validation_log().clone();
        drop(self);
        assert_eq!(log.error_count(), 0, "{:?}", log.recent_error_ids());
    }
}

fn storage_entry(binding: u32, read_only: bool) -> wgt::BindGroupLayoutEntry {
    wgt::BindGroupLayoutEntry {
        binding,
        visibility: wgt::ShaderStages::COMPUTE,
        ty: wgt::BindingType::Buffer {
            ty: wgt::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn scale_descriptor(shader: Handle<Shader>) -> ComputePipelineDescriptor {
    ComputePipelineDescriptor {
        label: Some(Cow::Borrowed("scale")),
        layout: vec![BindGroupLayoutDescriptor::new(
            "io",
            &[storage_entry(0, true), storage_entry(1, false)],
        )],
        immediate_size: 4,
        shader,
        zero_initialize_workgroup_memory: true,
        ..ComputePipelineDescriptor::default()
    }
}

fn storage(allocator: &Arc<MemoryAllocator>, name: &str, memory: MemoryUsage) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size: u64::from(VALUES) * 4,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        memory,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).expect("buffer")
}

/// Dispatches `pipeline` over `source`, returning what it wrote.
fn run_scale(device: &Arc<DeviceShared>, pipeline: &Arc<Pipeline>, multiplier: u32) -> Vec<u32> {
    let allocator = MemoryAllocator::new(device, AllocatorConfig::default()).expect("allocator");
    let source = storage(&allocator, "source", MemoryUsage::Upload);
    let destination = storage(&allocator, "destination", MemoryUsage::Readback);
    let input: Vec<u8> = (0..VALUES).flat_map(u32::to_ne_bytes).collect();
    source.map().unwrap().write(0, &input).unwrap();

    let layout = pipeline.layout();
    let descriptors = DescriptorAllocator::new(device);
    let set = descriptors
        .allocate(&layout.set_layouts()[0], "io")
        .unwrap();
    let (src, dst) = (
        [BufferBinding::whole(&source)],
        [BufferBinding::whole(&destination)],
    );
    let writes = [
        DescriptorWrite::Buffers {
            binding: 0,
            first_element: 0,
            buffers: &src,
        },
        DescriptorWrite::Buffers {
            binding: 1,
            first_element: 0,
            buffers: &dst,
        },
    ];
    // SAFETY: the set is new, so no submission uses it.
    unsafe { set.write(&writes) }.unwrap();

    let timeline = QueueTimeline::new(device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "scale").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.bind_pipeline(pipeline).unwrap();
    recorder
        .bind_descriptor_sets(vk::PipelineBindPoint::COMPUTE, layout, 0, &[&set], &[])
        .unwrap();
    recorder
        .push_constants(
            layout,
            vk::ShaderStageFlags::ALL,
            0,
            &multiplier.to_ne_bytes(),
        )
        .unwrap();
    // SAFETY: host writes before submission are visible to the dispatch, and
    // the barrier orders its writes before the host reads.
    unsafe { recorder.dispatch(VALUES / 64, 1, 1) }.unwrap();
    let written = [Access::ShaderStorageWrite(ShaderStage::Compute)];
    recorder
        .buffer_barrier(&destination, &written, &[Access::HostRead])
        .unwrap();
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());

    let mut output = vec![0_u8; input.len()];
    destination.map().unwrap().read(0, &mut output).unwrap();
    output
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_ne_bytes(*bytes))
        .collect()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn dispatches_a_compute_pipeline_from_a_bevy_descriptor() {
    let mut setup = Setup::new();
    let shader = setup.shader(SCALE_WGSL, 1);
    let desc = scale_descriptor(shader);
    let pipeline = setup.builder.compute(&mut setup.shaders, 0, &desc).unwrap();

    let output = run_scale(&setup.device, &pipeline, 3);
    let expected: Vec<u32> = (0..VALUES).map(|value| value * 3 + 1).collect();
    assert_eq!(output, expected);

    let constants = ComputePipelineDescriptor {
        constants: vec![(Cow::Borrowed("x"), 1.0)],
        ..desc.clone()
    };
    let refused = setup.builder.compute(&mut setup.shaders, 1, &constants);
    assert!(matches!(refused, Err(BuildError::OverridableConstants)));
    let misnamed = ComputePipelineDescriptor {
        entry_point: Some(Cow::Borrowed("missing")),
        ..desc
    };
    let refused = setup.builder.compute(&mut setup.shaders, 2, &misnamed);
    assert!(matches!(
        refused,
        Err(BuildError::EntryPoint(EntryPointError::NotFound { .. }))
    ));
    drop(pipeline);
    setup.finish();
}

fn mesh_descriptor(shader: &Handle<Shader>, depth: wgt::TextureFormat) -> RenderPipelineDescriptor {
    RenderPipelineDescriptor {
        label: Some(Cow::Borrowed("mesh")),
        vertex: VertexState {
            shader: shader.clone(),
            buffers: vec![VertexBufferLayout::from_vertex_formats(
                wgt::VertexStepMode::Vertex,
                [wgt::VertexFormat::Float32x3],
            )],
            ..VertexState::default()
        },
        depth_stencil: Some(wgt::DepthStencilState {
            format: depth,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgt::CompareFunction::Less),
            stencil: wgt::StencilState::default(),
            bias: wgt::DepthBiasState::default(),
        }),
        fragment: Some(FragmentState {
            shader: shader.clone(),
            targets: vec![Some(wgt::ColorTargetState {
                format: wgt::TextureFormat::Rgba8Unorm,
                blend: Some(wgt::BlendState::ALPHA_BLENDING),
                write_mask: wgt::ColorWrites::ALL,
            })],
            ..FragmentState::default()
        }),
        ..RenderPipelineDescriptor::default()
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn builds_render_pipelines_from_bevy_descriptors() {
    let mut setup = Setup::new();
    let shader = setup.shader(MESH_WGSL, 2);
    for (id, depth) in [
        wgt::TextureFormat::Depth24Plus,
        wgt::TextureFormat::Depth24PlusStencil8,
        wgt::TextureFormat::Stencil8,
    ]
    .into_iter()
    .enumerate()
    {
        let chosen = texture_format(depth, setup.builder.depth_formats());
        let features = format_features(&setup.device, chosen).optimal;
        assert!(
            features.contains(vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT),
            "{depth:?} became {chosen:?}, which can't be a depth attachment"
        );
        let desc = mesh_descriptor(&shader, depth);
        setup.builder.render(&mut setup.shaders, id, &desc).unwrap();
    }

    let mut no_fragment = mesh_descriptor(&shader, wgt::TextureFormat::Depth32Float);
    no_fragment.fragment = None;
    setup
        .builder
        .render(&mut setup.shaders, 3, &no_fragment)
        .unwrap();
    setup.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn builds_a_point_list_from_a_shader_without_a_point_size() {
    let mut setup = Setup::new();
    let shader = setup.shader(MESH_WGSL, 3);
    let mut desc = mesh_descriptor(&shader, wgt::TextureFormat::Depth32Float);
    desc.primitive.topology = wgt::PrimitiveTopology::PointList;
    setup.builder.render(&mut setup.shaders, 0, &desc).unwrap();
    setup.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_compute_shaders_that_do_not_fit_their_layout() {
    let mut setup = Setup::new();
    let shader = setup.shader(SCALE_WGSL, 4);
    let fits = scale_descriptor(shader);
    let mut without_bindings = fits.clone();
    without_bindings.layout.clear();
    let mut without_immediates = fits.clone();
    without_immediates.immediate_size = 0;
    for (id, desc) in [without_bindings, without_immediates].iter().enumerate() {
        let built = setup.builder.compute(&mut setup.shaders, id, desc);
        assert!(matches!(built, Err(BuildError::Interface(_))), "case {id}");
    }
    setup.finish();
}

/// The struct is 32 bytes with its padding, which no push constant is in.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn a_layout_needs_no_immediates_past_the_last_member() {
    let mut setup = Setup::new();
    let source = "struct Push { a: vec4<u32>, b: u32 }
        var<immediate> push: Push;
        @compute @workgroup_size(1) fn main() { _ = push.b; }";
    let shader = setup.shader(source, 6);
    for (id, (immediate_size, fits)) in [(20, true), (16, false)].into_iter().enumerate() {
        let desc = ComputePipelineDescriptor {
            shader: shader.clone(),
            immediate_size,
            ..ComputePipelineDescriptor::default()
        };
        let built = setup.builder.compute(&mut setup.shaders, id, &desc);
        assert_eq!(built.is_ok(), fits, "{immediate_size} bytes");
    }
    setup.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn fragment_shaders_read_part_of_a_vector_only_with_maintenance4() {
    let source = "struct Out {
            @builtin(position) position: vec4<f32>,
            @location(0) value: vec4<f32>,
        }
        @vertex fn vertex(@location(0) position: vec3<f32>) -> Out {
            return Out(vec4<f32>(position, 1.0), vec4<f32>());
        }
        @fragment fn fragment(@location(0) value: vec2<f32>) -> @location(0) vec4<f32> {
            return vec4<f32>(value, 0.0, 1.0);
        }";
    for enabled in [false, true] {
        let mut request = DeviceRequest::default();
        request
            .features
            .enable(|f: vk::PhysicalDeviceVulkan13Features| f.maintenance4(enabled));
        let mut setup = Setup::with(&request);
        let shader = setup.shader(source, 8);
        let desc = mesh_descriptor(&shader, wgt::TextureFormat::Depth32Float);
        let built = setup.builder.render(&mut setup.shaders, 0, &desc);
        match built {
            Ok(_) => assert!(enabled),
            Err(BuildError::Interface(_)) => assert!(!enabled),
            Err(error) => panic!("{error}"),
        }
        setup.finish();
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_render_shaders_that_do_not_fit_their_state() {
    let mut setup = Setup::new();
    let shader = setup.shader(MESH_WGSL, 5);
    let fits = mesh_descriptor(&shader, wgt::TextureFormat::Depth32Float);
    let mut without_attributes = fits.clone();
    without_attributes.vertex.buffers.clear();
    let mut integer_target = fits.clone();
    integer_target.fragment.as_mut().unwrap().targets = vec![Some(wgt::ColorTargetState {
        format: wgt::TextureFormat::Rgba8Uint,
        blend: None,
        write_mask: wgt::ColorWrites::ALL,
    })];
    let opaque = MESH_WGSL.replace(
        "-> @location(0) vec4<f32> {\n        return vec4<f32>(0.0, 1.0, 0.0, 1.0)",
        "-> @location(0) vec3<f32> {\n        return vec3<f32>(0.0, 1.0, 0.0)",
    );
    let opaque = setup.shader(opaque.leak(), 7);
    let mut without_alpha = mesh_descriptor(&opaque, wgt::TextureFormat::Depth32Float);
    let targets = &mut without_alpha.fragment.as_mut().unwrap().targets;
    targets[0].as_mut().unwrap().blend = None;
    let built = setup.builder.render(&mut setup.shaders, 0, &without_alpha);
    assert!(built.is_ok(), "only coverage needs the alpha");
    without_alpha.multisample.alpha_to_coverage_enabled = true;

    let refused = [without_attributes, integer_target, without_alpha];
    for (id, desc) in refused.iter().enumerate() {
        let built = setup.builder.render(&mut setup.shaders, id, desc);
        assert!(matches!(built, Err(BuildError::Interface(_))), "case {id}");
    }
    setup.finish();
}
