//! The triangle scene graphics device tests share: its shaders, vertex
//! and index buffers, a color target, and a buffer to read it back into.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{
    spirv_words, ColorTarget, GraphicsPipelineDesc, GraphicsState, Pipeline, ShaderModule,
    ShaderStage, Targets,
};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandList, CommandPool, CommandRecorder, QueueTimeline};
use crate::descriptor::PipelineLayout;
use crate::error::VulkanError;
use crate::image::{full_range, Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::TestDevice;

pub(crate) const VERTEX: &[u8] = include_bytes!("../test_shaders/triangle.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("../test_shaders/triangle.frag.spv");
const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
/// The target's width and height.
pub(crate) const SIZE: u32 = 64;
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Position then color, per vertex.
const VERTICES: [[f32; 6]; 3] = [
    [-0.5, -0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
    [0.5, -0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
    [0.0, 0.5, GREEN[0], GREEN[1], GREEN[2], GREEN[3]],
];
/// The vertex buffer's one binding.
pub(crate) const BINDINGS: [vk::VertexInputBindingDescription; 1] =
    [vk::VertexInputBindingDescription {
        binding: 0,
        stride: 24,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
/// Position and color.
pub(crate) const ATTRIBUTES: [vk::VertexInputAttributeDescription; 2] = [
    vk::VertexInputAttributeDescription {
        location: 0,
        binding: 0,
        format: vk::Format::R32G32_SFLOAT,
        offset: 0,
    },
    vk::VertexInputAttributeDescription {
        location: 1,
        binding: 0,
        format: vk::Format::R32G32B32A32_SFLOAT,
        offset: 8,
    },
];

/// The triangle's resources, and the target it draws into.
pub(crate) struct TriangleScene {
    pub vertices: Arc<Buffer>,
    pub indices: Arc<Buffer>,
    pub readback: Arc<Buffer>,
    pub image: Arc<Image>,
    pub view: Arc<ImageView>,
    pub layout: Arc<PipelineLayout>,
    /// Views rendered at once with multiview; 1 for none.
    pub views: u32,
}

impl TriangleScene {
    /// Uploads the triangle and makes a fresh target.
    pub fn new(test: &TestDevice) -> Self {
        Self::with_views(test, 1)
    }

    /// Like [`Self::new`], with a target of `views` layers rendered
    /// at once through multiview when there is more than one.
    pub fn with_views(test: &TestDevice, views: u32) -> Self {
        let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
        let vertex_bytes = vertex_bytes();
        let vertices = buffer(
            &allocator,
            "vertices",
            72,
            vk::BufferUsageFlags::VERTEX_BUFFER,
        );
        vertices.map().unwrap().write(0, &vertex_bytes).unwrap();
        let index_bytes: Vec<u8> = [0_u16, 1, 2].iter().flat_map(|i| i.to_ne_bytes()).collect();
        let indices = buffer(&allocator, "indices", 6, vk::BufferUsageFlags::INDEX_BUFFER);
        indices.map().unwrap().write(0, &index_bytes).unwrap();
        let readback = Buffer::new(
            &allocator,
            &BufferDesc {
                name: "readback",
                size: u64::from(SIZE * SIZE * 4 * views),
                usage: vk::BufferUsageFlags::TRANSFER_DST,
                memory: MemoryUsage::Readback,
                lifetime: Lifetime::General,
                priority: None,
            },
        )
        .unwrap();
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let desc = ImageDesc {
            extent: extent(),
            array_layers: views,
            ..ImageDesc::new("target", RGBA8, usage)
        };
        let image = Image::new(&allocator, &desc).unwrap();
        let view_type = if views > 1 {
            vk::ImageViewType::TYPE_2D_ARRAY
        } else {
            vk::ImageViewType::TYPE_2D
        };
        let view_desc = ImageViewDesc::whole(&image, view_type);
        let view = ImageView::new(&image, &view_desc).unwrap();
        let layout = PipelineLayout::new(&test.device, "empty", &[], &[]).unwrap();
        Self {
            vertices,
            indices,
            readback,
            image,
            view,
            layout,
            views,
        }
    }

    /// The multiview mask covering every view; 0 for a single view.
    pub fn view_mask(&self) -> u32 {
        if self.views > 1 {
            (1 << self.views) - 1
        } else {
            0
        }
    }

    /// The triangle pipeline, with `adjust` applied to its default state.
    pub fn pipeline(
        &self,
        test: &TestDevice,
        adjust: impl FnOnce(&mut GraphicsState<'_>),
    ) -> Result<Arc<Pipeline>, VulkanError> {
        self.with_desc(test, adjust, Pipeline::graphics)
    }

    /// What `build` makes from the triangle's pipeline description, with
    /// `adjust` applied to its default state.
    pub fn with_desc<T>(
        &self,
        test: &TestDevice,
        adjust: impl FnOnce(&mut GraphicsState<'_>),
        build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
    ) -> Result<T, VulkanError> {
        self.with_vertex_desc(test, VERTEX, adjust, build)
    }

    /// Like [`Self::with_desc`], with `vertex_spirv` in place of the
    /// triangle's vertex shader; it reads the same inputs.
    pub fn with_vertex_desc<T>(
        &self,
        test: &TestDevice,
        vertex_spirv: &[u8],
        adjust: impl FnOnce(&mut GraphicsState<'_>),
        build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
    ) -> Result<T, VulkanError> {
        self.with_stages_desc(test, vertex_spirv, &[], adjust, build)
    }

    /// Like [`Self::with_vertex_desc`], with `extra` stages between the
    /// vertex and fragment stages.
    pub fn with_stages_desc<T>(
        &self,
        test: &TestDevice,
        vertex_spirv: &[u8],
        extra: &[ShaderStage<'_>],
        adjust: impl FnOnce(&mut GraphicsState<'_>),
        build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
    ) -> Result<T, VulkanError> {
        let vertex = ShaderModule::new(
            &test.device,
            "triangle vertex",
            &spirv_words(vertex_spirv).unwrap(),
        )?;
        let mut front = vec![ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex)];
        front.extend_from_slice(extra);
        let with_vertices = |state: &mut GraphicsState<'_>| {
            state.vertex_input.bindings = &BINDINGS;
            state.vertex_input.attributes = &ATTRIBUTES;
            adjust(state);
        };
        self.with_front_desc(test, &front, with_vertices, build)
    }

    /// What `build` makes from a pipeline description with `front` stages
    /// before the triangle's fragment shader, no vertex input, and
    /// `adjust` applied to its default state.
    pub fn with_front_desc<T>(
        &self,
        test: &TestDevice,
        front: &[ShaderStage<'_>],
        adjust: impl FnOnce(&mut GraphicsState<'_>),
        build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
    ) -> Result<T, VulkanError> {
        self.with_fragment_desc(test, front, FRAGMENT, adjust, build)
    }

    /// Like [`Self::with_front_desc`], with `fragment_spirv` in place of
    /// the triangle's fragment shader; it reads the same input.
    pub fn with_fragment_desc<T>(
        &self,
        test: &TestDevice,
        front: &[ShaderStage<'_>],
        fragment_spirv: &[u8],
        adjust: impl FnOnce(&mut GraphicsState<'_>),
        build: impl FnOnce(&GraphicsPipelineDesc<'_>) -> Result<T, VulkanError>,
    ) -> Result<T, VulkanError> {
        let fragment = ShaderModule::new(
            &test.device,
            "triangle fragment",
            &spirv_words(fragment_spirv).unwrap(),
        )?;
        let mut stages = front.to_vec();
        stages.push(ShaderStage::new(vk::ShaderStageFlags::FRAGMENT, &fragment));
        let colors = [ColorTarget::new(RGBA8)];
        let targets = Targets {
            colors: &colors,
            view_mask: self.view_mask(),
            ..Targets::default()
        };
        let mut state = GraphicsState::new(&stages, targets);
        adjust(&mut state);
        build(&GraphicsPipelineDesc::new("triangle", &self.layout, state))
    }

    /// Moves the fresh target into a layout for drawing and begins
    /// rendering into it, cleared to transparent black.
    ///
    /// # Safety
    ///
    /// The target is fresh: no earlier list touched it.
    pub unsafe fn begin(&self, recorder: &mut CommandRecorder<'_>) {
        let none: Option<&mut vk::RenderingFragmentShadingRateAttachmentInfoKHR<'_>> = None;
        // SAFETY: as for this function.
        unsafe { self.begin_with(recorder, none) };
    }

    /// Like [`Self::begin`], with `next` chained onto the rendering info.
    ///
    /// # Safety
    ///
    /// As for [`Self::begin`], with anything `next` names ready for
    /// rendering and retained by the caller.
    pub unsafe fn begin_with<T: vk::ExtendsRenderingInfo + ?Sized>(
        &self,
        recorder: &mut CommandRecorder<'_>,
        next: Option<&mut T>,
    ) {
        let clear = vk::ClearValue {
            color: vk::ClearColorValue { float32: [0.0; 4] },
        };
        let attachment = [vk::RenderingAttachmentInfo::default()
            .image_view(self.view.raw())
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(clear)];
        let mut info = vk::RenderingInfo::default()
            .render_area(area())
            .layer_count(1)
            .view_mask(self.view_mask())
            .color_attachments(&attachment);
        if let Some(next) = next {
            info = info.push_next(next);
        }
        // SAFETY: the target is fresh, so discarding its contents is safe;
        // the view is retained.
        unsafe {
            recorder
                .image_barrier_on(
                    &self.image,
                    full_range(&self.image),
                    &[],
                    &[Access::ColorAttachmentWrite],
                    Contents::Discard,
                )
                .unwrap();
            recorder.retain(self.view.clone());
            recorder.begin_rendering(&info);
        }
    }

    /// Ends rendering and copies the target into the readback buffer.
    ///
    /// # Safety
    ///
    /// Rendering began with [`Self::begin`] in the same list.
    pub unsafe fn end_and_copy(&self, recorder: &mut CommandRecorder<'_>) {
        let layers = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .layer_count(self.views);
        let region = vk::BufferImageCopy::default()
            .image_subresource(layers)
            .image_extent(extent());
        // SAFETY: the barrier orders the draws before the copy, and the
        // copy before host reads.
        unsafe {
            recorder.end_rendering();
            recorder
                .image_barrier_on(
                    &self.image,
                    full_range(&self.image),
                    &[Access::ColorAttachmentWrite],
                    &[Access::TransferRead],
                    Contents::Keep,
                )
                .unwrap();
            recorder
                .copy_image_to_buffer(
                    &self.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    &self.readback,
                    &[region],
                )
                .unwrap();
            recorder
                .buffer_barrier(
                    &self.readback,
                    &[Access::TransferWrite],
                    &[Access::HostRead],
                )
                .unwrap();
        }
    }

    /// Draws the triangle with `pipeline` into the fresh target and reads
    /// it back, recording `body` between the bind and the draw.
    pub fn draw_with(
        &self,
        test: &TestDevice,
        pipeline: &Arc<Pipeline>,
        body: impl FnOnce(&mut CommandRecorder<'_>),
    ) {
        self.record_with(test, pipeline, |recorder| {
            body(recorder);
            // SAFETY: `body` set every state the pipeline reads.
            unsafe { recorder.draw(3, 1, 0, 0) }.unwrap();
        });
    }

    /// Like [`Self::draw_with`], with `record` making the draws itself.
    pub fn record_with(
        &self,
        test: &TestDevice,
        pipeline: &Arc<Pipeline>,
        record: impl FnOnce(&mut CommandRecorder<'_>),
    ) {
        let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
        let mut pool = CommandPool::new(&timeline, "triangle scene").unwrap();
        let mut recorder = pool.begin().unwrap();
        // SAFETY: the target is fresh; `record` sets every state the
        // pipeline reads before it draws.
        unsafe {
            self.begin(&mut recorder);
            recorder.bind_pipeline(pipeline).unwrap();
            recorder.set_viewports(0, &[viewport()]).unwrap();
            recorder.set_scissors(0, &[area()]).unwrap();
            recorder
                .bind_vertex_buffers(0, &[(&self.vertices, 0)])
                .unwrap();
            record(&mut recorder);
            self.end_and_copy(&mut recorder);
        }
        submit_and_wait(&timeline, recorder.finish().unwrap());
    }

    /// The target's pixels, once the list that copied them has finished.
    pub fn pixels(&self) -> Vec<u8> {
        let mut output = vec![0_u8; (SIZE * SIZE * 4 * self.views) as usize];
        self.readback.map().unwrap().read(0, &mut output).unwrap();
        output
    }
}

/// The triangle's vertex buffer contents.
pub(crate) fn vertex_bytes() -> Vec<u8> {
    VERTICES
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect()
}

/// The RGBA bytes of the pixel at (`x`, `y`) in `pixels`.
pub(crate) fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// The pixel the triangle covers at the target's center.
pub(crate) const INSIDE: [u8; 4] = [0, 255, 0, 255];

/// The whole target.
pub(crate) fn area() -> vk::Rect2D {
    vk::Rect2D::default().extent(vk::Extent2D {
        width: SIZE,
        height: SIZE,
    })
}

/// A viewport over the whole target.
pub(crate) fn viewport() -> vk::Viewport {
    vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: SIZE as f32,
        height: SIZE as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }
}

fn extent() -> vk::Extent3D {
    vk::Extent3D {
        width: SIZE,
        height: SIZE,
        depth: 1,
    }
}

fn buffer(
    allocator: &Arc<MemoryAllocator>,
    name: &str,
    size: u64,
    usage: vk::BufferUsageFlags,
) -> Arc<Buffer> {
    let desc = BufferDesc {
        name,
        size,
        usage,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(allocator, &desc).unwrap()
}

/// Submits `list`, waits for it, and releases it.
pub(crate) fn submit_and_wait(timeline: &Arc<QueueTimeline>, list: CommandList) {
    // SAFETY: no semaphores; the list orders its own work.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    timeline.maintain(usize::MAX);
}
