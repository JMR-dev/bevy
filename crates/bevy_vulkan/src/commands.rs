//! Records and submits one frame: clear, draw the triangle, transition for present.

use ash::vk;

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::error::{VkResultExt, VulkanError};
use bevy_vulkan_rhi::frame::{FrameSlot, FrameTicket};
use bevy_vulkan_rhi::swapchain::{color_subresource_range, AcquiredImage};

/// Background color behind the triangle.
pub const CLEAR_COLOR: [f32; 4] = [0.05, 0.05, 0.08, 1.0];

/// What one frame draws into and with.
pub(crate) struct FrameTarget<'a> {
    /// The acquired swapchain image.
    pub image: &'a AcquiredImage,
    /// Its size.
    pub extent: vk::Extent2D,
    /// The triangle pipeline.
    pub pipeline: vk::Pipeline,
}

/// Records the frame's commands into the slot's command buffer.
pub(crate) fn record_frame(
    device: &ash::Device,
    slot: &FrameSlot,
    target: &FrameTarget,
) -> Result<(), VulkanError> {
    let cmd = slot.command_buffer;
    let begin_info =
        vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    // SAFETY: the slot's pool was reset after the GPU finished its previous frame,
    // and every handle used below is alive for the duration of the frame.
    unsafe {
        device
            .begin_command_buffer(cmd, &begin_info)
            .during("vkBeginCommandBuffer")?;
        transition_to_attachment(device, cmd, target.image.image);
        draw_triangle(device, cmd, target);
        transition_to_present(device, cmd, target.image.image);
        device.end_command_buffer(cmd).during("vkEndCommandBuffer")
    }
}

/// Submits the slot's commands: waits for the image, signals presentation and the timeline.
pub(crate) fn submit_frame(
    device: &DeviceShared,
    slot: &FrameSlot,
    ticket: &FrameTicket,
    timeline: vk::Semaphore,
    image: &AcquiredImage,
) -> Result<(), VulkanError> {
    let waits = [vk::SemaphoreSubmitInfo::default()
        .semaphore(slot.image_available)
        .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
    let signals = [
        vk::SemaphoreSubmitInfo::default()
            .semaphore(image.render_finished)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
        vk::SemaphoreSubmitInfo::default()
            .semaphore(timeline)
            .value(ticket.signal_value())
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
    ];
    let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(slot.command_buffer)];
    let submit = vk::SubmitInfo2::default()
        .wait_semaphore_infos(&waits)
        .command_buffer_infos(&buffers)
        .signal_semaphore_infos(&signals);
    let queue = device.graphics_queue().lock();
    // SAFETY: the command buffer was fully recorded; `image_available` will be
    // signaled by the acquire that produced `image`; the timeline value increases;
    // the queue's lock is held.
    let submitted = unsafe {
        device
            .raw()
            .queue_submit2(*queue, &[submit], vk::Fence::null())
    };
    drop(queue);
    submitted
        .during("vkQueueSubmit2")
        .map_err(|error| device.note_error(error))
}

/// # Safety
/// `cmd` must be recording and `image` must be a live swapchain image.
unsafe fn transition_to_attachment(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    // The acquire semaphore is waited at COLOR_ATTACHMENT_OUTPUT, so this barrier's
    // source scope chains onto it. Old contents are discarded (UNDEFINED).
    let barrier = vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
        .src_access_mask(vk::AccessFlags2::NONE)
        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .image(image)
        .subresource_range(color_subresource_range());
    // SAFETY: upheld by the caller.
    unsafe { image_barrier(device, cmd, barrier) };
}

/// # Safety
/// `cmd` must be recording and `image` must be a live swapchain image.
unsafe fn transition_to_present(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    // Presentation is ordered by the render-finished semaphore, so no destination
    // stage or access is needed.
    let barrier = vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::NONE)
        .dst_access_mask(vk::AccessFlags2::NONE)
        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
        .image(image)
        .subresource_range(color_subresource_range());
    // SAFETY: upheld by the caller.
    unsafe { image_barrier(device, cmd, barrier) };
}

/// # Safety
/// `cmd` must be recording.
unsafe fn image_barrier(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    barrier: vk::ImageMemoryBarrier2,
) {
    let barriers = [barrier];
    let dependency = vk::DependencyInfo::default().image_memory_barriers(&barriers);
    // SAFETY: upheld by the caller; synchronization2 is enabled on the device.
    unsafe { device.cmd_pipeline_barrier2(cmd, &dependency) };
}

/// # Safety
/// `cmd` must be recording and the target's view must be in `COLOR_ATTACHMENT_OPTIMAL`.
unsafe fn draw_triangle(device: &ash::Device, cmd: vk::CommandBuffer, target: &FrameTarget) {
    let full_area = vk::Rect2D::default().extent(target.extent);
    let color_attachments = [vk::RenderingAttachmentInfo::default()
        .image_view(target.image.view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue {
            color: vk::ClearColorValue {
                float32: CLEAR_COLOR,
            },
        })];
    let rendering = vk::RenderingInfo::default()
        .render_area(full_area)
        .layer_count(1)
        .color_attachments(&color_attachments);
    // naga's SPIR-V output already flips Y, so a standard (positive-height) viewport
    // matches WGSL's clip space.
    let viewport = vk::Viewport::default()
        .width(target.extent.width as f32)
        .height(target.extent.height as f32)
        .max_depth(1.0);
    // SAFETY: upheld by the caller; dynamic rendering is enabled on the device and
    // the pipeline was built for this attachment format with dynamic viewport and scissor.
    unsafe {
        device.cmd_begin_rendering(cmd, &rendering);
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, target.pipeline);
        device.cmd_set_viewport(cmd, 0, &[viewport]);
        device.cmd_set_scissor(cmd, 0, &[full_area]);
        device.cmd_draw(cmd, 3, 1, 0, 0);
        device.cmd_end_rendering(cmd);
    }
}
