//! Function tables for the device extensions this crate wraps.

use core::ffi::CStr;

use crate::commands::LineStippleFns;
use crate::instance::InstanceShared;
use crate::query::CalibrationFns;

/// Loaded device-level functions of enabled extensions; `None` when an
/// extension isn't enabled. Later slices add a field per wrapped extension.
pub struct ExtensionFns {
    /// `VK_KHR_swapchain`, enabled only on presenting devices.
    pub(crate) swapchain: Option<ash::khr::swapchain::Device>,
    /// `VK_EXT_debug_utils`, an instance extension with device-level functions.
    pub(crate) debug_utils: Option<ash::ext::debug_utils::Device>,
    /// `VK_KHR_map_memory2`, used to map raw allocations when enabled.
    pub(crate) map_memory2: Option<ash::khr::map_memory2::Device>,
    /// `VK_EXT_pageable_device_local_memory`, whose call ash offers only
    /// raw.
    pub(crate) pageable_device_local_memory: Option<ash::ext::pageable_device_local_memory::Device>,
    /// `VK_EXT_host_image_copy`, for copies between host memory and images.
    pub(crate) host_image_copy: Option<ash::ext::host_image_copy::Device>,
    /// `VK_KHR_maintenance5`, for sized index buffers and area granularity.
    pub(crate) maintenance5: Option<ash::khr::maintenance5::Device>,
    /// `VK_KHR_maintenance6`, for binds that name shader stages.
    pub(crate) maintenance6: Option<ash::khr::maintenance6::Device>,
    /// `VK_KHR_push_descriptor`, for descriptors recorded into command lists.
    pub(crate) push_descriptor: Option<ash::khr::push_descriptor::Device>,
    /// `VK_EXT_descriptor_buffer`, for descriptors written into buffers.
    pub(crate) descriptor_buffer: Option<ash::ext::descriptor_buffer::Device>,
    /// `VK_KHR_calibrated_timestamps` or its EXT original.
    pub(crate) calibration: Option<CalibrationFns>,
    /// `VK_AMD_buffer_marker`, for markers written as commands finish.
    pub(crate) buffer_marker: Option<ash::amd::buffer_marker::Device>,
    /// `VK_NV_device_diagnostic_checkpoints`, for checkpoints read after a loss.
    pub(crate) checkpoints: Option<ash::nv::device_diagnostic_checkpoints::Device>,
    /// `VK_EXT_extended_dynamic_state2`, for logic op and patch control
    /// points. `VK_EXT_shader_object` brings it too, as it does
    /// `vertex_input_dynamic_state` and `extended_dynamic_state3`.
    pub(crate) extended_dynamic_state2: Option<ash::ext::extended_dynamic_state2::Device>,
    /// `VK_EXT_vertex_input_dynamic_state`.
    pub(crate) vertex_input_dynamic_state: Option<ash::ext::vertex_input_dynamic_state::Device>,
    /// `VK_EXT_color_write_enable`.
    pub(crate) color_write_enable: Option<ash::ext::color_write_enable::Device>,
    /// `VK_EXT_extended_dynamic_state3`.
    pub(crate) extended_dynamic_state3: Option<ash::ext::extended_dynamic_state3::Device>,
    /// `VK_KHR_line_rasterization` or its EXT original, for line stipple.
    pub(crate) line_stipple: Option<LineStippleFns>,
    /// `VK_EXT_depth_bias_control`.
    pub(crate) depth_bias_control: Option<ash::ext::depth_bias_control::Device>,
    /// `VK_KHR_pipeline_executable_properties`.
    pub(crate) pipeline_executable_properties:
        Option<ash::khr::pipeline_executable_properties::Device>,
    /// `VK_EXT_shader_module_identifier`.
    pub(crate) shader_module_identifier: Option<ash::ext::shader_module_identifier::Device>,
    /// `VK_EXT_sample_locations`.
    pub(crate) sample_locations: Option<ash::ext::sample_locations::Device>,
    /// `VK_EXT_discard_rectangles`.
    pub(crate) discard_rectangles: Option<ash::ext::discard_rectangles::Device>,
    /// `VK_NV_clip_space_w_scaling`.
    pub(crate) clip_space_w_scaling: Option<ash::nv::clip_space_w_scaling::Device>,
    /// `VK_NV_scissor_exclusive`.
    pub(crate) scissor_exclusive: Option<ash::nv::scissor_exclusive::Device>,
    /// `VK_EXT_attachment_feedback_loop_dynamic_state`.
    pub(crate) attachment_feedback_loop_dynamic_state:
        Option<ash::ext::attachment_feedback_loop_dynamic_state::Device>,
    /// `VK_KHR_dynamic_rendering_local_read`.
    pub(crate) dynamic_rendering_local_read: Option<ash::khr::dynamic_rendering_local_read::Device>,
    /// `VK_EXT_device_fault`, for fault reports after a loss.
    pub(crate) device_fault: Option<ash::ext::device_fault::Device>,
    /// `VK_EXT_shader_object`.
    pub(crate) shader_object: Option<ash::ext::shader_object::Device>,
    /// `VK_EXT_multi_draw`; ash 0.38 has only its raw functions.
    pub(crate) multi_draw: Option<ash::ext::multi_draw::Device>,
    /// `VK_EXT_conditional_rendering`; ash 0.38 has only its raw functions.
    pub(crate) conditional_rendering: Option<ash::ext::conditional_rendering::Device>,
    /// `VK_EXT_transform_feedback`; ash 0.38 has only its raw functions.
    pub(crate) transform_feedback: Option<ash::ext::transform_feedback::Device>,
    /// `VK_EXT_swapchain_maintenance1`.
    pub(crate) swapchain_maintenance1: Option<ash::ext::swapchain_maintenance1::Device>,
    /// `VK_EXT_hdr_metadata`.
    pub(crate) hdr_metadata: Option<ash::ext::hdr_metadata::Device>,
    /// `VK_KHR_present_wait`.
    pub(crate) present_wait: Option<ash::khr::present_wait::Device>,
    /// `VK_NV_low_latency2`.
    pub(crate) low_latency2: Option<ash::nv::low_latency2::Device>,
    /// `VK_EXT_display_control`.
    pub(crate) display_control: Option<ash::ext::display_control::Device>,
    /// `VK_KHR_external_memory_fd`.
    #[cfg(unix)]
    pub(crate) external_memory_fd: Option<ash::khr::external_memory_fd::Device>,
    /// `VK_KHR_external_semaphore_fd`.
    #[cfg(unix)]
    pub(crate) external_semaphore_fd: Option<ash::khr::external_semaphore_fd::Device>,
    /// `VK_KHR_external_fence_fd`.
    #[cfg(unix)]
    pub(crate) external_fence_fd: Option<ash::khr::external_fence_fd::Device>,
    /// `VK_EXT_external_memory_host`.
    pub(crate) external_memory_host: Option<ash::ext::external_memory_host::Device>,
    /// `VK_EXT_image_drm_format_modifier`.
    pub(crate) image_drm_format_modifier: Option<ash::ext::image_drm_format_modifier::Device>,
    /// `VK_KHR_acceleration_structure`.
    pub(crate) acceleration_structure: Option<ash::khr::acceleration_structure::Device>,
    /// `VK_KHR_ray_tracing_pipeline`.
    pub(crate) ray_tracing_pipeline: Option<ash::khr::ray_tracing_pipeline::Device>,
    /// `VK_KHR_deferred_host_operations`.
    pub(crate) deferred_host_operations: Option<ash::khr::deferred_host_operations::Device>,
    /// `VK_KHR_ray_tracing_maintenance1`.
    pub(crate) ray_tracing_maintenance1: Option<ash::khr::ray_tracing_maintenance1::Device>,
    /// `VK_EXT_opacity_micromap`, whose commands ash offers only raw.
    pub(crate) opacity_micromap: Option<ash::ext::opacity_micromap::Device>,
    /// `VK_EXT_mesh_shader`.
    pub(crate) mesh_shader: Option<ash::ext::mesh_shader::Device>,
    /// `VK_NVX_image_view_handle`, whose calls ash offers only raw.
    pub(crate) image_view_handle: Option<ash::nvx::image_view_handle::Device>,
    /// `VK_NV_cuda_kernel_launch` (provisional).
    pub(crate) cuda_kernel_launch: Option<ash::nv::cuda_kernel_launch::Device>,
    /// `VK_NVX_binary_import`, whose calls ash offers only raw.
    pub(crate) binary_import: Option<ash::nvx::binary_import::Device>,
    /// `VK_NV_device_generated_commands`, whose calls ash offers only raw.
    pub(crate) device_generated_commands: Option<ash::nv::device_generated_commands::Device>,
    /// `VK_NV_device_generated_commands_compute`.
    pub(crate) device_generated_commands_compute:
        Option<ash::nv::device_generated_commands_compute::Device>,
    /// `VK_NV_memory_decompression`.
    pub(crate) memory_decompression: Option<ash::nv::memory_decompression::Device>,
    /// `VK_NV_copy_memory_indirect`.
    pub(crate) copy_memory_indirect: Option<ash::nv::copy_memory_indirect::Device>,
    /// `VK_NV_optical_flow`, whose calls ash offers only raw.
    pub(crate) optical_flow: Option<ash::nv::optical_flow::Device>,
    /// `VK_KHR_video_queue`, whose calls ash offers only raw.
    pub(crate) video_queue: Option<ash::khr::video_queue::Device>,
    /// `VK_KHR_video_encode_queue`, whose calls ash offers only raw.
    pub(crate) video_encode_queue: Option<ash::khr::video_encode_queue::Device>,
    /// `VK_KHR_video_decode_queue`, whose call ash offers only raw.
    pub(crate) video_decode_queue: Option<ash::khr::video_decode_queue::Device>,
    /// `VK_KHR_fragment_shading_rate`, whose commands ash offers only raw.
    pub(crate) fragment_shading_rate: Option<ash::khr::fragment_shading_rate::Device>,
    /// `VK_NV_shading_rate_image`, whose commands ash offers only raw.
    pub(crate) shading_rate_image: Option<ash::nv::shading_rate_image::Device>,
    /// `VK_NV_fragment_shading_rate_enums`, whose command ash offers only
    /// raw.
    pub(crate) fragment_shading_rate_enums: Option<ash::nv::fragment_shading_rate_enums::Device>,
}

impl ExtensionFns {
    /// Loads the tables for the extensions in `enabled` and the instance's.
    pub(crate) fn load(
        instance: &InstanceShared,
        device: &ash::Device,
        enabled: &[&'static CStr],
    ) -> Self {
        let is_enabled = |name: &CStr| enabled.contains(&name);
        // Shader objects bring these extensions' setters along.
        let brings_setters =
            |name: &CStr| is_enabled(name) || is_enabled(ash::ext::shader_object::NAME);
        Self {
            swapchain: is_enabled(ash::khr::swapchain::NAME)
                .then(|| ash::khr::swapchain::Device::new(&instance.instance, device)),
            debug_utils: instance
                .has_debug_utils()
                .then(|| ash::ext::debug_utils::Device::new(&instance.instance, device)),
            map_memory2: is_enabled(ash::khr::map_memory2::NAME)
                .then(|| ash::khr::map_memory2::Device::new(&instance.instance, device)),
            pageable_device_local_memory: is_enabled(ash::ext::pageable_device_local_memory::NAME)
                .then(|| {
                    ash::ext::pageable_device_local_memory::Device::new(&instance.instance, device)
                }),
            host_image_copy: is_enabled(ash::ext::host_image_copy::NAME)
                .then(|| ash::ext::host_image_copy::Device::new(&instance.instance, device)),
            maintenance5: is_enabled(ash::khr::maintenance5::NAME)
                .then(|| ash::khr::maintenance5::Device::new(&instance.instance, device)),
            maintenance6: is_enabled(ash::khr::maintenance6::NAME)
                .then(|| ash::khr::maintenance6::Device::new(&instance.instance, device)),
            push_descriptor: is_enabled(ash::khr::push_descriptor::NAME)
                .then(|| ash::khr::push_descriptor::Device::new(&instance.instance, device)),
            descriptor_buffer: is_enabled(ash::ext::descriptor_buffer::NAME)
                .then(|| ash::ext::descriptor_buffer::Device::new(&instance.instance, device)),
            calibration: CalibrationFns::load(instance, device, enabled),
            buffer_marker: is_enabled(ash::amd::buffer_marker::NAME)
                .then(|| ash::amd::buffer_marker::Device::new(&instance.instance, device)),
            checkpoints: is_enabled(ash::nv::device_diagnostic_checkpoints::NAME).then(|| {
                ash::nv::device_diagnostic_checkpoints::Device::new(&instance.instance, device)
            }),
            extended_dynamic_state2: brings_setters(ash::ext::extended_dynamic_state2::NAME).then(
                || ash::ext::extended_dynamic_state2::Device::new(&instance.instance, device),
            ),
            vertex_input_dynamic_state: brings_setters(ash::ext::vertex_input_dynamic_state::NAME)
                .then(|| {
                    ash::ext::vertex_input_dynamic_state::Device::new(&instance.instance, device)
                }),
            color_write_enable: is_enabled(ash::ext::color_write_enable::NAME)
                .then(|| ash::ext::color_write_enable::Device::new(&instance.instance, device)),
            extended_dynamic_state3: brings_setters(ash::ext::extended_dynamic_state3::NAME).then(
                || ash::ext::extended_dynamic_state3::Device::new(&instance.instance, device),
            ),
            line_stipple: LineStippleFns::load(instance, device, enabled),
            depth_bias_control: is_enabled(ash::ext::depth_bias_control::NAME)
                .then(|| ash::ext::depth_bias_control::Device::new(&instance.instance, device)),
            pipeline_executable_properties: is_enabled(
                ash::khr::pipeline_executable_properties::NAME,
            )
            .then(|| {
                ash::khr::pipeline_executable_properties::Device::new(&instance.instance, device)
            }),
            shader_module_identifier: is_enabled(ash::ext::shader_module_identifier::NAME).then(
                || ash::ext::shader_module_identifier::Device::new(&instance.instance, device),
            ),
            sample_locations: is_enabled(ash::ext::sample_locations::NAME)
                .then(|| ash::ext::sample_locations::Device::new(&instance.instance, device)),
            discard_rectangles: is_enabled(ash::ext::discard_rectangles::NAME)
                .then(|| ash::ext::discard_rectangles::Device::new(&instance.instance, device)),
            clip_space_w_scaling: is_enabled(ash::nv::clip_space_w_scaling::NAME)
                .then(|| ash::nv::clip_space_w_scaling::Device::new(&instance.instance, device)),
            scissor_exclusive: is_enabled(ash::nv::scissor_exclusive::NAME)
                .then(|| ash::nv::scissor_exclusive::Device::new(&instance.instance, device)),
            attachment_feedback_loop_dynamic_state: is_enabled(
                ash::ext::attachment_feedback_loop_dynamic_state::NAME,
            )
            .then(|| {
                ash::ext::attachment_feedback_loop_dynamic_state::Device::new(
                    &instance.instance,
                    device,
                )
            }),
            dynamic_rendering_local_read: is_enabled(ash::khr::dynamic_rendering_local_read::NAME)
                .then(|| {
                    ash::khr::dynamic_rendering_local_read::Device::new(&instance.instance, device)
                }),
            device_fault: is_enabled(ash::ext::device_fault::NAME)
                .then(|| ash::ext::device_fault::Device::new(&instance.instance, device)),
            shader_object: is_enabled(ash::ext::shader_object::NAME)
                .then(|| ash::ext::shader_object::Device::new(&instance.instance, device)),
            multi_draw: is_enabled(ash::ext::multi_draw::NAME)
                .then(|| ash::ext::multi_draw::Device::new(&instance.instance, device)),
            conditional_rendering: is_enabled(ash::ext::conditional_rendering::NAME)
                .then(|| ash::ext::conditional_rendering::Device::new(&instance.instance, device)),
            transform_feedback: is_enabled(ash::ext::transform_feedback::NAME)
                .then(|| ash::ext::transform_feedback::Device::new(&instance.instance, device)),
            swapchain_maintenance1: is_enabled(ash::ext::swapchain_maintenance1::NAME)
                .then(|| ash::ext::swapchain_maintenance1::Device::new(&instance.instance, device)),
            hdr_metadata: is_enabled(ash::ext::hdr_metadata::NAME)
                .then(|| ash::ext::hdr_metadata::Device::new(&instance.instance, device)),
            present_wait: is_enabled(ash::khr::present_wait::NAME)
                .then(|| ash::khr::present_wait::Device::new(&instance.instance, device)),
            low_latency2: is_enabled(ash::nv::low_latency2::NAME)
                .then(|| ash::nv::low_latency2::Device::new(&instance.instance, device)),
            display_control: is_enabled(ash::ext::display_control::NAME)
                .then(|| ash::ext::display_control::Device::new(&instance.instance, device)),
            #[cfg(unix)]
            external_memory_fd: is_enabled(ash::khr::external_memory_fd::NAME)
                .then(|| ash::khr::external_memory_fd::Device::new(&instance.instance, device)),
            #[cfg(unix)]
            external_semaphore_fd: is_enabled(ash::khr::external_semaphore_fd::NAME)
                .then(|| ash::khr::external_semaphore_fd::Device::new(&instance.instance, device)),
            #[cfg(unix)]
            external_fence_fd: is_enabled(ash::khr::external_fence_fd::NAME)
                .then(|| ash::khr::external_fence_fd::Device::new(&instance.instance, device)),
            external_memory_host: is_enabled(ash::ext::external_memory_host::NAME)
                .then(|| ash::ext::external_memory_host::Device::new(&instance.instance, device)),
            image_drm_format_modifier: is_enabled(ash::ext::image_drm_format_modifier::NAME).then(
                || ash::ext::image_drm_format_modifier::Device::new(&instance.instance, device),
            ),
            acceleration_structure: is_enabled(ash::khr::acceleration_structure::NAME)
                .then(|| ash::khr::acceleration_structure::Device::new(&instance.instance, device)),
            ray_tracing_pipeline: is_enabled(ash::khr::ray_tracing_pipeline::NAME)
                .then(|| ash::khr::ray_tracing_pipeline::Device::new(&instance.instance, device)),
            deferred_host_operations: is_enabled(ash::khr::deferred_host_operations::NAME).then(
                || ash::khr::deferred_host_operations::Device::new(&instance.instance, device),
            ),
            ray_tracing_maintenance1: is_enabled(ash::khr::ray_tracing_maintenance1::NAME).then(
                || ash::khr::ray_tracing_maintenance1::Device::new(&instance.instance, device),
            ),
            opacity_micromap: is_enabled(ash::ext::opacity_micromap::NAME)
                .then(|| ash::ext::opacity_micromap::Device::new(&instance.instance, device)),
            mesh_shader: is_enabled(ash::ext::mesh_shader::NAME)
                .then(|| ash::ext::mesh_shader::Device::new(&instance.instance, device)),
            image_view_handle: is_enabled(ash::nvx::image_view_handle::NAME)
                .then(|| ash::nvx::image_view_handle::Device::new(&instance.instance, device)),
            cuda_kernel_launch: is_enabled(ash::nv::cuda_kernel_launch::NAME)
                .then(|| ash::nv::cuda_kernel_launch::Device::new(&instance.instance, device)),
            binary_import: is_enabled(ash::nvx::binary_import::NAME)
                .then(|| ash::nvx::binary_import::Device::new(&instance.instance, device)),
            device_generated_commands: is_enabled(ash::nv::device_generated_commands::NAME).then(
                || ash::nv::device_generated_commands::Device::new(&instance.instance, device),
            ),
            device_generated_commands_compute: is_enabled(
                ash::nv::device_generated_commands_compute::NAME,
            )
            .then(|| {
                ash::nv::device_generated_commands_compute::Device::new(&instance.instance, device)
            }),
            memory_decompression: is_enabled(ash::nv::memory_decompression::NAME)
                .then(|| ash::nv::memory_decompression::Device::new(&instance.instance, device)),
            copy_memory_indirect: is_enabled(ash::nv::copy_memory_indirect::NAME)
                .then(|| ash::nv::copy_memory_indirect::Device::new(&instance.instance, device)),
            optical_flow: is_enabled(ash::nv::optical_flow::NAME)
                .then(|| ash::nv::optical_flow::Device::new(&instance.instance, device)),
            video_queue: is_enabled(ash::khr::video_queue::NAME)
                .then(|| ash::khr::video_queue::Device::new(&instance.instance, device)),
            video_encode_queue: is_enabled(ash::khr::video_encode_queue::NAME)
                .then(|| ash::khr::video_encode_queue::Device::new(&instance.instance, device)),
            video_decode_queue: is_enabled(ash::khr::video_decode_queue::NAME)
                .then(|| ash::khr::video_decode_queue::Device::new(&instance.instance, device)),
            fragment_shading_rate: is_enabled(ash::khr::fragment_shading_rate::NAME)
                .then(|| ash::khr::fragment_shading_rate::Device::new(&instance.instance, device)),
            shading_rate_image: is_enabled(ash::nv::shading_rate_image::NAME)
                .then(|| ash::nv::shading_rate_image::Device::new(&instance.instance, device)),
            fragment_shading_rate_enums: is_enabled(ash::nv::fragment_shading_rate_enums::NAME)
                .then(|| {
                    ash::nv::fragment_shading_rate_enums::Device::new(&instance.instance, device)
                }),
        }
    }
}
