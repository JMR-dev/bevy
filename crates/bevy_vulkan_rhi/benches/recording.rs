//! How long recording a command takes, checks included:
//! `cargo bench -p bevy_vulkan_rhi --bench recording`.
//!
//! Records lists of memory barriers and of draws, and prints what one
//! command of each took. Nothing is submitted. The device is the one that
//! `DeviceShared::new` picks: the one `BEVY_VULKAN_ADAPTER_NAME` names, or
//! else the best by its type. `VK_DRIVER_FILES` picks the driver, and
//! `taskset` a core to keep the numbers steady.
//!
//! `cargo test --benches` runs this too, to see that it still works. It
//! records little then, and nothing where there is no device.

#![expect(unsafe_code, reason = "records draws, whose state it vouches for")]
#![expect(
    clippy::print_stdout,
    reason = "a benchmark's results are what it prints"
)]

extern crate alloc;

use alloc::sync::Arc;
use core::hint::black_box;
use core::time::Duration;
use std::time::Instant;

use ash::vk;
use bevy_vulkan_rhi::barrier::{Access, Contents, Shader};
use bevy_vulkan_rhi::buffer::{Buffer, BufferDesc};
use bevy_vulkan_rhi::capabilities::feature_set::FeatureSet;
use bevy_vulkan_rhi::commands::{CommandPool, CommandRecorder, QueueTimeline};
use bevy_vulkan_rhi::descriptor::PipelineLayout;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::device_request::DeviceRequest;
use bevy_vulkan_rhi::error::VulkanError;
use bevy_vulkan_rhi::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use bevy_vulkan_rhi::instance::{InstanceOptions, InstanceShared};
use bevy_vulkan_rhi::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use bevy_vulkan_rhi::pipeline::{
    spirv_words, ColorTarget, GraphicsPipelineDesc, GraphicsState, Pipeline, ShaderModule,
    ShaderStage, Targets,
};
use bevy_vulkan_rhi::queue_selection::QueueRole;

const VERTEX: &[u8] = include_bytes!("../src/test_shaders/triangle.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("../src/test_shaders/triangle.frag.spv");
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SIZE: u32 = 64;
/// A position and a color, as the vertex shader reads them.
const VERTEX_BYTES: u64 = 24;

/// How much to record.
#[derive(Clone, Copy)]
struct Size {
    /// Commands in one list.
    commands: u32,
    /// Lists recorded of each kind. The first warms up and isn't counted.
    lists: usize,
}

/// What `cargo bench` records, for its numbers.
const FULL: Size = Size {
    commands: 10_000,
    lists: 11,
};
/// What `cargo test --benches` records.
const ONCE: Size = Size {
    commands: 10,
    lists: 2,
};

/// What the draws need: a target, a pipeline for it and vertices.
struct Scene {
    image: Arc<Image>,
    view: Arc<ImageView>,
    pipeline: Arc<Pipeline>,
    vertices: Arc<Buffer>,
}

impl Scene {
    fn new(device: &Arc<DeviceShared>) -> Self {
        let allocator = MemoryAllocator::new(device, AllocatorConfig::default()).unwrap();
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        let desc = ImageDesc {
            extent: vk::Extent3D {
                width: SIZE,
                height: SIZE,
                depth: 1,
            },
            ..ImageDesc::new("target", FORMAT, usage)
        };
        let image = Image::new(&allocator, &desc).unwrap();
        let view_desc = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
        let view = ImageView::new(&image, &view_desc).unwrap();
        let vertices = BufferDesc {
            name: "vertices",
            size: 3 * VERTEX_BYTES,
            usage: vk::BufferUsageFlags::VERTEX_BUFFER,
            memory: MemoryUsage::Upload,
            lifetime: Lifetime::General,
            priority: None,
        };
        Self {
            image,
            view,
            pipeline: pipeline(device),
            vertices: Buffer::new(&allocator, &vertices).unwrap(),
        }
    }

    /// Begins rendering into the target with everything a draw reads
    /// bound.
    fn begin(&self, recorder: &mut CommandRecorder<'_>) {
        let attachment = [vk::RenderingAttachmentInfo::default()
            .image_view(self.view.raw())
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let info = vk::RenderingInfo::default()
            .render_area(area())
            .layer_count(1)
            .color_attachments(&attachment);
        let after = [Access::ColorAttachmentWrite];
        // SAFETY: no other list touches the target, whose contents may go.
        // The view is retained, and the list is never run.
        unsafe {
            recorder
                .image_barrier_on(
                    &self.image,
                    full_range(&self.image),
                    &[],
                    &after,
                    Contents::Discard,
                )
                .unwrap();
            recorder.retain(self.view.clone());
            recorder.begin_rendering(&info).unwrap();
        }
        recorder.bind_pipeline(&self.pipeline).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&self.vertices, 0)])
            .unwrap();
    }
}

/// The pipeline of the crate's test triangle.
fn pipeline(device: &Arc<DeviceShared>) -> Arc<Pipeline> {
    let module = |name, spirv| {
        let words = spirv_words(spirv).unwrap();
        // SAFETY: `glslc` wrote the files in `test_shaders`.
        unsafe { ShaderModule::new(device, name, &words) }.unwrap()
    };
    let (vertex, fragment) = (module("vertex", VERTEX), module("fragment", FRAGMENT));
    let stages = [
        ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex),
        ShaderStage::new(vk::ShaderStageFlags::FRAGMENT, &fragment),
    ];
    let bindings = [vk::VertexInputBindingDescription::default().stride(24)];
    let attribute = |location, format, offset| {
        vk::VertexInputAttributeDescription::default()
            .location(location)
            .format(format)
            .offset(offset)
    };
    let attributes = [
        attribute(0, vk::Format::R32G32_SFLOAT, 0),
        attribute(1, vk::Format::R32G32B32A32_SFLOAT, 8),
    ];
    let colors = [ColorTarget::new(FORMAT)];
    let targets = Targets {
        colors: &colors,
        ..Targets::default()
    };
    let mut state = GraphicsState::new(&stages, targets);
    state.vertex_input.bindings = &bindings;
    state.vertex_input.attributes = &attributes;
    let layout = PipelineLayout::new(device, "empty", &[], &[]).unwrap();
    let desc = GraphicsPipelineDesc::new("triangle", &layout, state);
    // SAFETY: the shaders are written for each other and for this state.
    unsafe { Pipeline::graphics(&desc) }.unwrap()
}

fn area() -> vk::Rect2D {
    vk::Rect2D::default().extent(vk::Extent2D {
        width: SIZE,
        height: SIZE,
    })
}

fn viewport() -> vk::Viewport {
    vk::Viewport::default()
        .width(SIZE as f32)
        .height(SIZE as f32)
        .max_depth(1.0)
}

/// Records the barrier between an upload and its first sampling, over and
/// over.
fn record_barriers(recorder: &mut CommandRecorder<'_>, _: &Scene, commands: u32) -> Duration {
    let before = [Access::TransferWrite];
    let after = [Access::ShaderSampledRead(Shader::Fragment)];
    let start = Instant::now();
    for _ in 0..commands {
        recorder.memory_barrier(&before, &after).unwrap();
    }
    start.elapsed()
}

/// Records draws of the triangle inside one rendering.
fn record_draws(recorder: &mut CommandRecorder<'_>, scene: &Scene, commands: u32) -> Duration {
    scene.begin(recorder);
    let start = Instant::now();
    for _ in 0..commands {
        // SAFETY: `Scene::begin` bound all that the pipeline reads.
        unsafe { recorder.draw(3, 1, 0, 0) }.unwrap();
    }
    let elapsed = start.elapsed();
    // SAFETY: rendering began in this list, with no queries inside.
    unsafe { recorder.end_rendering() };
    elapsed
}

/// Records `size.lists` lists with `record` and prints the time one
/// command took in the middle one and in the fastest.
fn report(
    name: &str,
    timeline: &Arc<QueueTimeline>,
    scene: &Scene,
    size: Size,
    record: fn(&mut CommandRecorder<'_>, &Scene, u32) -> Duration,
) {
    let mut times = Vec::with_capacity(size.lists);
    for _ in 0..size.lists {
        let mut pool = CommandPool::new(timeline, name).unwrap();
        let mut recorder = pool.begin().unwrap();
        times.push(record(&mut recorder, scene, size.commands));
        drop(recorder.finish().unwrap());
    }
    let counted = &mut times[1..];
    counted.sort_unstable();
    let commands = size.commands;
    let each = |list: Duration| list.as_nanos() / u128::from(commands);
    println!(
        "{name}: {} ns each (median of {} lists of {commands}), {} ns in the fastest",
        each(counted[counted.len() / 2]),
        counted.len(),
        each(counted[0]),
    );
}

/// Prints what asking `features` for a name takes when nothing by that
/// name is on, which goes through every struct the set holds.
fn report_lookup(name: &str, features: &FeatureSet, lookups: u32) {
    let start = Instant::now();
    for _ in 0..lookups {
        let on = black_box(features).is_on(black_box("noSuchFeature"));
        assert!(!black_box(on));
    }
    let each = start.elapsed().as_nanos() / u128::from(lookups);
    println!("lookups by name in {name}: {each} ns each");
}

/// The device that [`DeviceShared::new`] picks for a default request,
/// without a window.
fn open_device() -> Result<Arc<DeviceShared>, VulkanError> {
    let instance = InstanceShared::new(InstanceOptions::default())?;
    DeviceShared::new(&instance, &DeviceRequest::default(), None)
}

fn main() {
    // Cargo passes `--bench` when it runs a benchmark for its numbers.
    let measures = std::env::args().any(|argument| argument == "--bench");
    let size = if measures { FULL } else { ONCE };
    let device = match open_device() {
        Ok(device) => device,
        Err(error) => {
            println!("nothing recorded: {error}");
            return;
        }
    };
    println!("device: {}", device.name);
    let timeline = QueueTimeline::new(&device, QueueRole::Graphics).unwrap();
    let scene = Scene::new(&device);
    report("barriers", &timeline, &scene, size, record_barriers);
    report("draws", &timeline, &scene, size, record_draws);
    let enabled = device.enabled_features();
    report_lookup("the enabled features", enabled, size.commands);
    let offered = &device.support().features;
    report_lookup("all the device offers", offered, size.commands);
}
